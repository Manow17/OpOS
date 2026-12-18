//! The campaign's own packet encoders (written apart from the stack's):
//! Ethernet, ARP, IPv4, ICMP, UDP, TCP, IPv6, ICMPv6 and DHCP, with their
//! checksums.

pub type Mac = [u8; 6];

pub const OUR_MAC: Mac = [0x02, 0, 0, 0, 0, 0x0F];
pub const PEER_MAC: Mac = [0x02, 0, 0, 0, 0, 0x01];
pub const BCAST: Mac = [0xFF; 6];
pub const ME: [u8; 4] = [192, 0, 2, 15];
pub const PEER: [u8; 4] = [192, 0, 2, 1];
pub const ME6: [u8; 16] = [0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0F];
pub const PEER6: [u8; 16] = [0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01];
pub const PEER_LL: [u8; 16] = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01];
pub const ALL_NODES: [u8; 16] = [0xff, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01];

/// The Internet checksum of `parts` laid end to end.
pub fn csum(parts: &[&[u8]]) -> u16 {
    let mut sum = 0u64;
    let mut odd: Option<u8> = None;
    for p in parts {
        for &b in *p {
            match odd.take() {
                Some(h) => sum += u64::from(u16::from_be_bytes([h, b])),
                None => odd = Some(b),
            }
        }
    }
    if let Some(h) = odd {
        sum += u64::from(u16::from_be_bytes([h, 0]));
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

pub fn eth(dst: Mac, src: Mac, ethertype: u16, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(14 + payload.len());
    f.extend_from_slice(&dst);
    f.extend_from_slice(&src);
    f.extend_from_slice(&ethertype.to_be_bytes());
    f.extend_from_slice(payload);
    f
}

pub fn arp(op: u16, sha: Mac, spa: [u8; 4], tha: Mac, tpa: [u8; 4]) -> Vec<u8> {
    let mut b = vec![0, 1, 8, 0, 6, 4];
    b.extend_from_slice(&op.to_be_bytes());
    b.extend_from_slice(&sha);
    b.extend_from_slice(&spa);
    b.extend_from_slice(&tha);
    b.extend_from_slice(&tpa);
    b
}

/// An IPv4 header with `opts` (padded to four bytes) and `payload`.
#[allow(clippy::too_many_arguments)]
pub fn ipv4(src: [u8; 4], dst: [u8; 4], proto: u8, id: u16, frag: u16, ttl: u8, opts: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut o = opts.to_vec();
    while o.len() % 4 != 0 {
        o.push(0);
    }
    o.truncate(40);
    let hl = 20 + o.len();
    let total = (hl + payload.len()).min(0xFFFF) as u16;
    let mut h = vec![0x40 | (hl / 4) as u8, 0];
    h.extend_from_slice(&total.to_be_bytes());
    h.extend_from_slice(&id.to_be_bytes());
    h.extend_from_slice(&frag.to_be_bytes());
    h.extend_from_slice(&[ttl, proto, 0, 0]);
    h.extend_from_slice(&src);
    h.extend_from_slice(&dst);
    h.extend_from_slice(&o);
    let c = csum(&[&h]);
    h[10..12].copy_from_slice(&c.to_be_bytes());
    h.extend_from_slice(payload);
    h
}

fn pseudo4(src: [u8; 4], dst: [u8; 4], proto: u8, len: usize) -> Vec<u8> {
    let mut p = Vec::with_capacity(12);
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.extend_from_slice(&[0, proto]);
    p.extend_from_slice(&(len as u16).to_be_bytes());
    p
}

fn pseudo6(src: [u8; 16], dst: [u8; 16], next: u8, len: usize) -> Vec<u8> {
    let mut p = Vec::with_capacity(40);
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.extend_from_slice(&(len as u32).to_be_bytes());
    p.extend_from_slice(&[0, 0, 0, next]);
    p
}

/// Where the transport checksum is in a segment of protocol `proto`.
fn sum_at(proto: u8) -> Option<usize> {
    match proto {
        6 => Some(16),
        17 => Some(6),
        58 => Some(2),
        _ => None,
    }
}

/// Puts the transport checksum of `seg` (protocol `proto`) right for
/// an IPv4 or IPv6 pseudo-header.
pub fn fix_l4(seg: &mut [u8], proto: u8, pseudo: &[u8]) {
    let Some(at) = sum_at(proto) else { return };
    if seg.len() < at + 2 {
        return;
    }
    seg[at] = 0;
    seg[at + 1] = 0;
    let mut c = csum(&[pseudo, seg]);
    if proto == 17 && c == 0 {
        c = 0xFFFF;
    }
    seg[at..at + 2].copy_from_slice(&c.to_be_bytes());
}

pub fn fix4(seg: &mut [u8], proto: u8, src: [u8; 4], dst: [u8; 4]) {
    if proto == 1 {
        if seg.len() >= 4 {
            seg[2] = 0;
            seg[3] = 0;
            let c = csum(&[seg]);
            seg[2..4].copy_from_slice(&c.to_be_bytes());
        }
        return;
    }
    let p = pseudo4(src, dst, proto, seg.len());
    fix_l4(seg, proto, &p);
}

pub fn fix6(seg: &mut [u8], proto: u8, src: [u8; 16], dst: [u8; 16]) {
    let p = pseudo6(src, dst, proto, seg.len());
    fix_l4(seg, proto, &p);
}

pub fn udp(sport: u16, dport: u16, data: &[u8]) -> Vec<u8> {
    let mut u = Vec::with_capacity(8 + data.len());
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&((8 + data.len()).min(0xFFFF) as u16).to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(data);
    u
}

pub fn icmp(kind: u8, code: u8, rest: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut b = vec![kind, code, 0, 0];
    b.extend_from_slice(&rest);
    b.extend_from_slice(data);
    b
}

pub const FIN: u8 = 1;
pub const SYN: u8 = 2;
pub const RST: u8 = 4;
pub const PSH: u8 = 8;
pub const ACK: u8 = 16;

/// A TCP segment (checksum left to [`fix4`] / [`fix6`]).
#[allow(clippy::too_many_arguments)]
pub fn tcp(sport: u16, dport: u16, seq: u32, ack: u32, flags: u8, win: u16, opts: &[u8], data: &[u8]) -> Vec<u8> {
    let mut o = opts.to_vec();
    o.truncate(40);
    while o.len() % 4 != 0 {
        o.push(1);
    }
    let mut t = Vec::with_capacity(20 + o.len() + data.len());
    t.extend_from_slice(&sport.to_be_bytes());
    t.extend_from_slice(&dport.to_be_bytes());
    t.extend_from_slice(&seq.to_be_bytes());
    t.extend_from_slice(&ack.to_be_bytes());
    t.push((((20 + o.len()) / 4) as u8) << 4);
    t.push(flags);
    t.extend_from_slice(&win.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 0]);
    t.extend_from_slice(&o);
    t.extend_from_slice(data);
    t
}

/// An IPv6 header and `payload` (whose first header is `next`).
pub fn ipv6(src: [u8; 16], dst: [u8; 16], next: u8, hops: u8, payload: &[u8]) -> Vec<u8> {
    let mut h = vec![0x60, 0, 0, 0];
    h.extend_from_slice(&(payload.len().min(0xFFFF) as u16).to_be_bytes());
    h.push(next);
    h.push(hops);
    h.extend_from_slice(&src);
    h.extend_from_slice(&dst);
    h.extend_from_slice(payload);
    h
}

/// The Ethernet multicast address of an IPv6 group.
pub fn mcast_mac(group: [u8; 16]) -> Mac {
    [0x33, 0x33, group[12], group[13], group[14], group[15]]
}

/// A BOOTP/DHCP message from the server: op 2, `xid`, `yiaddr`, then
/// `options` after the magic cookie.
pub fn dhcp(xid: u32, yiaddr: [u8; 4], chaddr: Mac, options: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 240];
    b[0] = 2;
    b[1] = 1;
    b[2] = 6;
    b[4..8].copy_from_slice(&xid.to_be_bytes());
    b[16..20].copy_from_slice(&yiaddr);
    b[20..24].copy_from_slice(&PEER);
    b[28..34].copy_from_slice(&chaddr);
    b[236..240].copy_from_slice(&[99, 130, 83, 99]);
    b.extend_from_slice(options);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_come_out_as_rfc_1071_says() {
        // RFC 1071's example: 00 01 f2 03 f4 f5 f6 f7 sums to ddf2.
        assert_eq!(csum(&[&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]]), !0xddf2);
        // Split at an odd byte, the same.
        assert_eq!(csum(&[&[0x00, 0x01, 0xf2], &[0x03, 0xf4, 0xf5, 0xf6, 0xf7]]), !0xddf2);
        let h = ipv4(ME, PEER, 17, 1, 0, 64, &[], b"");
        assert_eq!(csum(&[&h]), 0);
        let mut u = udp(1, 2, b"abc");
        fix4(&mut u, 17, ME, PEER);
        assert_eq!(csum(&[&pseudo4(ME, PEER, 17, u.len()), &u]), 0);
    }
}
