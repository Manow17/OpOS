//! The peer's scripts above Ethernet (Phase 6 piece 2): it is 192.0.2.1,
//! the router, DHCP server and DNS server of 192.0.2.0/24, and answers ARP
//! for its address in every one of these scripts.
//!
//! | Script | What the peer does |
//! | --- | --- |
//! | `dhcp lease S [T1 T2]` | offers and acknowledges 192.0.2.15 for S seconds (any DISCOVER, then the REQUEST); "leased 192.0.2.15 for S s after DISCOVER" (or "after INIT-REBOOT") |
//! | `dhcp renew` | acknowledges the next REQUEST, which must be a renewal (unicast to the server from 192.0.2.15, ciaddr set, no server id or requested address); "renewed" |
//! | `dhcp rebind` | ignores renewals and acknowledges the broadcast REQUEST that follows; "rebound after N ignored" |
//! | `dhcp silent MS` | answers nothing for MS ms; "ignored N" |
//! | `dhcp nak` | refuses the next REQUEST; "naked renew" (or rebind, request, reboot) |
//! | `dhcp reboot` | acknowledges an INIT-REBOOT REQUEST for 192.0.2.15; "rebooted" |
//! | `dhcp conflict` | offers 192.0.2.16, then answers the guest's ARP probe for it as a third host; "declined 192.0.2.16" when the DECLINE comes |
//! | `arp-ask` | asks for 192.0.2.15; "is-at MAC" |
//! | `arp-unsolicited IP` | sends a reply nobody asked for, from a third host claiming IP; "sent" |
//! | `ping-guest N SIZE` | N echo requests of SIZE bytes to the guest; "replied N avg_us A min_us B" |
//! | `serve N` | answers N datagrams: echo requests, UDP to port 7 (echoed, in fragments if large), UDP to other ports (port unreachable); "served N" |
//! | `udp-closed PORT` | UDP to a closed port of the guest; "port unreachable" if it answers so, quoting the datagram |
//! | `proto-unknown` | a datagram of protocol 253; "protocol unreachable" |
//! | `icmp-burst N PORT` | N datagrams to a closed port at once; "unreachable K of N" (errors within 1.5 s) |
//! | `frags MODE LEN PORT` | a UDP datagram of LEN bytes to PORT in 512-byte fragments, in MODE order (forward, reverse, shuffle, dup, overlap); "sent K fragments" |

use super::Peer;
use super::frame::{GUEST_MAC, PEER_MAC};
use super::ip::*;
use std::time::{Duration, Instant};

/// How long a script waits for what it expects.
const WAIT: Duration = Duration::from_secs(60);

/// The peer's state between scripts.
pub struct IpState {
    pub terms: LeaseTerms,
    reasm: Reassembly,
    id: u16,
    pub v6: super::ip6::State6,
}

impl Default for IpState {
    fn default() -> IpState {
        IpState { terms: LeaseTerms { addr: GUEST_IP, lease: 3600, t1: 1800, t2: 3150 }, reasm: Reassembly::default(), id: 0x7000, v6: Default::default() }
    }
}

/// The byte at `i` of the datagrams `frags` sends.
pub fn frag_byte(i: usize) -> u8 {
    (i * 7 + 3 + i / 509) as u8
}

impl Peer {
    pub(super) fn next_id(&mut self) -> u16 {
        self.ip.id = self.ip.id.wrapping_add(1);
        self.ip.id
    }

    /// Waits up to `timeout` for a frame `want` accepts (it may queue
    /// frames to send), answering ARP requests for the peer's address on
    /// the way. Ok(None) when the time is up.
    pub(super) fn wait<T>(&mut self, timeout: Duration, mut want: impl FnMut(&mut IpState, &[u8], &mut Vec<Vec<u8>>) -> Option<T>) -> Result<Option<T>, String> {
        let end = Instant::now() + timeout;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let f = match self.next_any_frame(left) {
                Ok(f) => f,
                Err(e) if e.starts_with("no frame") => return Ok(None),
                Err(e) => return Err(e),
            };
            let mut out = Vec::new();
            if let Some(a) = parse_arp(&f).filter(|a| a.op == 1 && a.tpa == PEER_IP && a.spa != [0; 4]) {
                out.push(ether(a.sha, PEER_MAC, 0x0806, &arp(2, PEER_MAC, PEER_IP, a.sha, a.spa)));
            }
            let got = want(&mut self.ip, &f, &mut out);
            if !out.is_empty() {
                self.send_all(out.into_iter())?;
            }
            if got.is_some() {
                return Ok(got);
            }
        }
    }

    pub(super) fn run_ip(&mut self, words: &[&str], script: &str) -> Result<String, String> {
        let num = |i: usize| -> Result<usize, String> { words.get(i).and_then(|w| w.parse().ok()).ok_or_else(|| format!("network peer: bad script {script:?}")) };
        match (words.first().copied(), words.get(1).copied()) {
            (Some("dhcp"), Some(sub)) => self.dhcp(sub, words, script),
            (Some("arp-ask"), _) => {
                self.send_all(std::iter::once(ether(BROADCAST_MAC, PEER_MAC, 0x0806, &arp(1, PEER_MAC, PEER_IP, [0; 6], GUEST_IP))))?;
                let r = self.wait(Duration::from_secs(10), |_, f, _| parse_arp(f).filter(|a| a.op == 2 && a.spa == GUEST_IP).map(|a| (a, f[..6].to_vec())))?;
                Ok(match r {
                    None => "fail no reply".into(),
                    Some((a, dst)) if a.tha != PEER_MAC || a.tpa != PEER_IP || dst != PEER_MAC => format!("fail reply {a:?} to {dst:02x?}"),
                    Some((a, _)) => format!("is-at {}", a.sha.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")),
                })
            }
            (Some("arp-unsolicited"), Some(ip)) => {
                let a = parse_ip(ip).ok_or_else(|| format!("network peer: bad script {script:?}"))?;
                self.send_all(std::iter::once(ether(GUEST_MAC, OTHER_MAC, 0x0806, &arp(2, OTHER_MAC, a, GUEST_MAC, GUEST_IP))))?;
                Ok("sent".into())
            }
            (Some("ping-guest"), _) => {
                let (n, size) = (num(1)?, num(2)?);
                let data: Vec<u8> = (0..size).map(|i| (i % 23) as u8 + b'a').collect();
                let (mut sum, mut min) = (0u128, u128::MAX);
                for seq in 0..n as u16 {
                    let id = self.next_id();
                    let msg = icmp(8, 0, echo_rest(0x5050, seq), &data);
                    let t = Instant::now();
                    let frames: Vec<Vec<u8>> = fragments(PEER_IP, GUEST_IP, 1, id, &msg, 1480).into_iter().map(|p| ether(GUEST_MAC, PEER_MAC, 0x0800, &p)).collect();
                    self.send_all(frames.into_iter())?;
                    let reply = self.wait(Duration::from_secs(10), |st, f, _| {
                        let p = st.reasm.add(parse_ipv4(f)?)?;
                        (p.proto == 1 && p.src == GUEST_IP && p.payload.get(..2) == Some(&[0, 0][..]) && p.payload.get(4..8) == Some(&echo_rest(0x5050, seq)[..])).then_some(p)
                    })?;
                    let Some(p) = reply else { return Ok(format!("fail no reply to echo {seq}")) };
                    if checksum(&[&p.payload]) != 0 || p.payload[8..] != data[..] {
                        return Ok(format!("fail reply {seq} differs"));
                    }
                    let us = t.elapsed().as_micros();
                    sum += us;
                    min = min.min(us);
                }
                Ok(format!("replied {n} avg_us {} min_us {min}", sum / n.max(1) as u128))
            }
            (Some("serve"), _) => {
                let n = num(1)?;
                for k in 0..n {
                    let done = self.wait(WAIT, |st, f, out| {
                        let p = st.reasm.add(parse_ipv4(f)?)?;
                        if p.dst != PEER_IP {
                            return None;
                        }
                        st.id = st.id.wrapping_add(1);
                        let id = st.id;
                        let reply: Vec<u8> = match p.proto {
                            1 if p.payload.first() == Some(&8) => {
                                let mut m = p.payload.clone();
                                m[0] = 0;
                                m[2] = 0;
                                m[3] = 0;
                                let c = checksum(&[&m]);
                                m[2..4].copy_from_slice(&c.to_be_bytes());
                                m
                            }
                            17 => {
                                let (sp, dp, data) = parse_udp(&p)?;
                                if dp == 7 {
                                    let u = udp(PEER_IP, 7, p.src, sp, &data);
                                    for q in fragments(PEER_IP, p.src, 17, id, &u, 1480) {
                                        out.push(ether(GUEST_MAC, PEER_MAC, 0x0800, &q));
                                    }
                                    return Some(());
                                }
                                let mut quote = p.header.clone();
                                quote.extend_from_slice(&p.payload[..p.payload.len().min(8)]);
                                out.push(ether(GUEST_MAC, PEER_MAC, 0x0800, &ipv4(PEER_IP, p.src, 1, id, false, 0, &icmp(3, 3, [0; 4], &quote))));
                                return Some(());
                            }
                            _ => return None,
                        };
                        for q in fragments(PEER_IP, p.src, 1, id, &reply, 1480) {
                            out.push(ether(GUEST_MAC, PEER_MAC, 0x0800, &q));
                        }
                        Some(())
                    })?;
                    if done.is_none() {
                        return Ok(format!("fail served {k} of {n}"));
                    }
                }
                Ok(format!("served {n}"))
            }
            (Some("udp-closed"), _) => {
                let port = num(1)? as u16;
                let id = self.next_id();
                let pkt = ipv4(PEER_IP, GUEST_IP, 17, id, false, 0, &udp(PEER_IP, 4444, GUEST_IP, port, b"knock knock"));
                self.send_all(std::iter::once(ether(GUEST_MAC, PEER_MAC, 0x0800, &pkt)))?;
                let r = self.wait(Duration::from_secs(5), |_, f, _| parse_ipv4(f).filter(|p| p.proto == 1 && p.src == GUEST_IP))?;
                Ok(match r {
                    None => "none".into(),
                    Some(p) if p.payload[..2] == [3, 3] && p.payload.get(8..8 + pkt.len()) == Some(&pkt[..]) && checksum(&[&p.payload]) == 0 => "port unreachable".into(),
                    Some(p) => format!("fail ICMP {:?}", &p.payload[..p.payload.len().min(12)]),
                })
            }
            (Some("proto-unknown"), _) => {
                let id = self.next_id();
                let pkt = ipv4(PEER_IP, GUEST_IP, 253, id, false, 0, b"experimental");
                self.send_all(std::iter::once(ether(GUEST_MAC, PEER_MAC, 0x0800, &pkt)))?;
                let r = self.wait(Duration::from_secs(5), |_, f, _| parse_ipv4(f).filter(|p| p.proto == 1 && p.src == GUEST_IP))?;
                Ok(match r {
                    None => "none".into(),
                    Some(p) if p.payload[..2] == [3, 2] => "protocol unreachable".into(),
                    Some(p) => format!("fail ICMP {:?}", &p.payload[..2]),
                })
            }
            (Some("icmp-burst"), _) => {
                let (n, port) = (num(1)?, num(2)? as u16);
                let mut frames = Vec::new();
                for k in 0..n {
                    let id = self.next_id();
                    frames.push(ether(GUEST_MAC, PEER_MAC, 0x0800, &ipv4(PEER_IP, GUEST_IP, 17, id, false, 0, &udp(PEER_IP, 5000 + k as u16, GUEST_IP, port, b"burst"))));
                }
                self.send_all(frames.into_iter())?;
                let mut got = 0;
                let _ = self.wait(Duration::from_millis(1500), |_, f, _| {
                    if parse_ipv4(f).is_some_and(|p| p.proto == 1 && p.payload.first() == Some(&3)) {
                        got += 1;
                    }
                    None::<()>
                })?;
                Ok(format!("unreachable {got} of {n}"))
            }
            (Some("frags"), Some(mode)) => {
                let (len, port) = (num(2)?, num(3)? as u16);
                let data: Vec<u8> = (0..len).map(frag_byte).collect();
                let id = self.next_id();
                let u = udp(PEER_IP, 5555, GUEST_IP, port, &data);
                let mut pieces = fragments(PEER_IP, GUEST_IP, 17, id, &u, 512);
                match mode {
                    "forward" => {}
                    "reverse" => pieces.reverse(),
                    "shuffle" => {
                        let (even, odd): (Vec<_>, Vec<_>) = pieces.into_iter().enumerate().partition(|(k, _)| k % 2 == 0);
                        pieces = odd.into_iter().rev().chain(even).map(|(_, p)| p).collect();
                    }
                    "dup" => pieces = pieces.into_iter().flat_map(|p| [p.clone(), p]).collect(),
                    "overlap" => {
                        // Eight bytes of other data over the end of the
                        // first fragment.
                        let extra = ipv4(PEER_IP, GUEST_IP, 17, id, true, 504, &[0xEE; 16]);
                        pieces.insert(1, extra);
                    }
                    _ => return Err(format!("network peer: bad script {script:?}")),
                }
                let k = pieces.len();
                self.send_all(pieces.into_iter().map(|p| ether(GUEST_MAC, PEER_MAC, 0x0800, &p)))?;
                Ok(format!("sent {k} fragments"))
            }
            _ => match self.run_ip6(words, script).or_else(|| self.run_tcp(words, script)).or_else(|| self.run_dns(words)) {
                Some(r) => r,
                None => Err(format!("network peer: unknown script {script:?}")),
            },
        }
    }

    pub(super) fn dhcp(&mut self, sub: &str, words: &[&str], script: &str) -> Result<String, String> {
        let num = |i: usize| -> Option<u32> { words.get(i).and_then(|w| w.parse().ok()) };
        let fail_none = |what: &str| Ok(format!("fail no {what} within {} s", WAIT.as_secs()));
        match sub {
            "lease" | "conflict" => {
                let conflict = sub == "conflict";
                let lease = if conflict { 3600 } else { num(2).ok_or_else(|| format!("network peer: bad script {script:?}"))? };
                let terms = LeaseTerms { addr: if conflict { CONFLICT_IP } else { GUEST_IP }, lease, t1: num(3).unwrap_or(lease / 2), t2: num(4).unwrap_or((u64::from(lease) * 7 / 8) as u32) };
                self.ip.terms = terms;
                let how = self.wait(WAIT, |_, f, out| {
                    let m = parse_dhcp(f).filter(is_guest)?;
                    match m.kind() {
                        DISCOVER => {
                            out.push(dhcp_reply(&m, OFFER, &terms));
                            None
                        }
                        REQUEST if m.ip_option(50) == Some(terms.addr) => {
                            out.push(dhcp_reply(&m, ACK, &terms));
                            Some(if m.ip_option(54) == Some(PEER_IP) { "DISCOVER" } else { "INIT-REBOOT" })
                        }
                        _ => None,
                    }
                })?;
                let Some(how) = how else { return fail_none("REQUEST") };
                if !conflict {
                    return Ok(format!("leased {} for {lease} s after {how}", ip_str(terms.addr)));
                }
                // The guest probes the address: a third host has it.
                let probed = self.wait(Duration::from_secs(10), |_, f, out| {
                    let a = parse_arp(f).filter(|a| a.spa == [0; 4] && a.tpa == CONFLICT_IP && a.sha == GUEST_MAC)?;
                    out.push(ether(GUEST_MAC, OTHER_MAC, 0x0806, &arp(2, OTHER_MAC, CONFLICT_IP, a.sha, [0; 4])));
                    Some(())
                })?;
                if probed.is_none() {
                    self.ip.terms.addr = GUEST_IP;
                    return Ok("fail no ARP probe for 192.0.2.16".into());
                }
                let declined = self.wait(Duration::from_secs(10), |_, f, _| parse_dhcp(f).filter(|m| is_guest(m) && m.kind() == DECLINE))?;
                self.ip.terms = IpState::default().terms;
                Ok(match declined {
                    None => "fail no DECLINE".into(),
                    Some(m) if m.ip_option(50) != Some(CONFLICT_IP) || m.ip_option(54) != Some(PEER_IP) => format!("fail DECLINE options {:?}", m.options),
                    Some(_) => "declined 192.0.2.16".into(),
                })
            }
            "renew" | "rebind" | "nak" | "reboot" => {
                let terms = self.ip.terms;
                let mut ignored = 0;
                let r = self.wait(WAIT, |_, f, out| {
                    let m = parse_dhcp(f).filter(is_guest)?;
                    let what = match m.kind() {
                        REQUEST if m.ciaddr == terms.addr && m.to == PEER_IP && m.from == terms.addr => "renew",
                        REQUEST if m.ciaddr == terms.addr && m.to == BROADCAST_IP => "rebind",
                        REQUEST if m.ip_option(54).is_some() => "request",
                        REQUEST => "reboot",
                        _ => return None,
                    };
                    match sub {
                        "nak" => {
                            out.push(dhcp_reply(&m, NAK, &terms));
                            Some(format!("naked {what}"))
                        }
                        "rebind" if what == "renew" => {
                            ignored += 1;
                            None
                        }
                        _ => {
                            if what != sub {
                                return Some(format!("fail a {what} REQUEST ({:?}) where a {sub} was expected", m.options.keys().collect::<Vec<_>>()));
                            }
                            if (what == "renew" || what == "rebind") && (m.options.contains_key(&50) || m.options.contains_key(&54)) {
                                return Some(format!("fail a {what} REQUEST with a requested address or server id"));
                            }
                            if what == "reboot" && (m.ip_option(50) != Some(terms.addr) || m.ciaddr != [0; 4]) {
                                return Some("fail INIT-REBOOT without the address".into());
                            }
                            out.push(dhcp_reply(&m, ACK, &terms));
                            Some(match what {
                                "renew" => "renewed".into(),
                                "rebind" => format!("rebound after {ignored} ignored"),
                                _ => "rebooted".into(),
                            })
                        }
                    }
                })?;
                r.map_or_else(|| fail_none("REQUEST"), Ok)
            }
            "silent" => {
                let ms = u64::from(num(2).ok_or_else(|| format!("network peer: bad script {script:?}"))?);
                let mut n = 0;
                let _ = self.wait(Duration::from_millis(ms), |_, f, _| {
                    if parse_dhcp(f).is_some_and(|m| is_guest(&m)) {
                        n += 1;
                    }
                    None::<()>
                })?;
                Ok(format!("ignored {n}"))
            }
            _ => Err(format!("network peer: unknown script {script:?}")),
        }
    }
}

fn parse_ip(s: &str) -> Option<Ip> {
    let v: Vec<u8> = s.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    v.try_into().ok()
}
