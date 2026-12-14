//! The peer's own IPv4, TCP and UDP checksum checks (RFC 791, 793, 768 and
//! 1071), written apart from the kernel's: the checksum offload tests send
//! IPv4 frames through the peer's `echo-ipv4`, which says whether each
//! frame's checksums are right before it sends the frame back.

use super::frame::Ether;

pub const ETHERTYPE_IPV4: u16 = 0x0800;
const TCP: u8 = 6;
const UDP: u8 = 17;

/// The ones' complement sum of `bytes` as 16-bit big-endian words, folded.
fn sum16(bytes: &[u8], mut acc: u64) -> u16 {
    for w in bytes.chunks(2) {
        acc += u64::from(u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0)]));
    }
    while acc > 0xFFFF {
        acc = (acc & 0xFFFF) + (acc >> 16);
    }
    acc as u16
}

/// What the peer found in an IPv4 frame's checksums: `ok`, or the fields
/// that are wrong (`bad-ip`, `bad-l4`, `bad-ip+l4`), or `not-ipv4` with
/// the reason.
pub fn check(frame: &[u8]) -> String {
    let Some((h, ip)) = Ether::parse(frame) else { return "not-ipv4 (short)".into() };
    if h.ethertype != ETHERTYPE_IPV4 || ip.len() < 20 || ip[0] >> 4 != 4 {
        return "not-ipv4".into();
    }
    let ihl = usize::from(ip[0] & 0xF) * 4;
    let total = usize::from(u16::from_be_bytes([ip[2], ip[3]]));
    if ihl < 20 || total < ihl || total > ip.len() {
        return format!("not-ipv4 (header {ihl}, total {total}, {} bytes)", ip.len());
    }
    let ip_ok = sum16(&ip[..ihl], 0) == 0xFFFF;
    let seg = &ip[ihl..total];
    let l4_ok = match ip[9] {
        p @ (TCP | UDP) => {
            let field = if p == TCP { 16 } else { 6 };
            if seg.len() < field + 2 {
                false
            } else if p == UDP && seg[6] == 0 && seg[7] == 0 {
                true // no checksum
            } else {
                let mut pseudo = [0u8; 12];
                pseudo[..8].copy_from_slice(&ip[12..20]);
                pseudo[9] = p;
                pseudo[10..].copy_from_slice(&(seg.len() as u16).to_be_bytes());
                sum16(seg, u64::from(sum16(&pseudo, 0))) == 0xFFFF
            }
        }
        _ => true,
    };
    match (ip_ok, l4_ok) {
        (true, true) => "ok".into(),
        (false, true) => "bad-ip".into(),
        (true, false) => "bad-l4".into(),
        (false, false) => "bad-ip+l4".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A UDP datagram in IPv4 with both checksums right (worked by hand
    /// from RFC 1071's rule: the sum of every word, checksums included,
    /// is all ones).
    fn udp_frame() -> Vec<u8> {
        let mut f = vec![0u8; 14];
        f[12] = 0x08;
        let payload = b"checksum";
        let total = 20 + 8 + payload.len();
        let mut ip = vec![0x45, 0, 0, total as u8, 0, 1, 0, 0, 64, UDP, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2];
        let c = !sum16(&ip, 0);
        ip[10..12].copy_from_slice(&c.to_be_bytes());
        let mut udp = vec![0x30, 0x39, 0x00, 0x07, 0, (8 + payload.len()) as u8, 0, 0];
        udp.extend_from_slice(payload);
        let pseudo = [10, 0, 0, 1, 10, 0, 0, 2, 0, UDP, 0, udp.len() as u8];
        let c = !sum16(&udp, u64::from(sum16(&pseudo, 0)));
        udp[6..8].copy_from_slice(&c.to_be_bytes());
        f.extend_from_slice(&ip);
        f.extend_from_slice(&udp);
        f
    }

    #[test]
    fn right_and_wrong_checksums_are_told_apart() {
        let f = udp_frame();
        assert_eq!(check(&f), "ok");
        let mut bad_ip = f.clone();
        bad_ip[14 + 10] ^= 1;
        assert_eq!(check(&bad_ip), "bad-ip");
        let mut bad_l4 = f.clone();
        bad_l4[14 + 20 + 9] ^= 0x40;
        assert_eq!(check(&bad_l4), "bad-l4");
        let mut both = bad_l4.clone();
        both[14 + 11] ^= 2;
        assert_eq!(check(&both), "bad-ip+l4");
        // A zero UDP checksum means none; padding after the datagram is
        // not part of it.
        let mut none = f.clone();
        none[14 + 26..14 + 28].fill(0);
        none.extend_from_slice(&[0xAA; 10]);
        assert_eq!(check(&none), "ok");
        assert!(check(&f[..30]).starts_with("not-ipv4"));
    }
}
