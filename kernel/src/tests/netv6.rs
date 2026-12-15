//! Self-tests of IPv6 (Phase 6 piece 8), run by the harness's network
//! step after IPv4's. On the peer's link the peer is fe80::1, the router of
//! 2001:db8:1::/64 (its own address 2001:db8:1::1); on slirp's, QEMU
//! advertises fec0::/64 and carries fec0::2 to the host's ::1, where the
//! harness runs a TCP service on the port `opos.tcpsvc6` names.
//!
//! * `net6_link_local`: every Ethernet interface has a link-local address
//!   (its identifier RFC 7217's, from the registry's secret), ::1 on
//!   loopback.
//! * `net6_loopback`: ping ::1, UDP and TCP over ::1, a dual-stack
//!   listener taking an IPv4 connection. OPOS-METRIC `net_ping`
//!   (loopback6).
//! * `net6_slaac`: the peer's advertisement gives an address on
//!   2001:db8:1::/64 after three probes, its DNS server and the router.
//! * `net6_ping_both_ways`: echoes and UDP to the peer (its address found
//!   by neighbour discovery), small and fragmented; the peer's echoes to
//!   the guest. OPOS-METRIC `net_ping` (peer6).
//! * `net6_fragments`: the peer's fragments forward and reverse are
//!   reassembled; overlapping ones drop the datagram (RFC 5722).
//! * `net6_unreachable`: a neighbour that never answers: three
//!   solicitations, then address unreachable to the sender.
//! * `net6_redirect`: the router's redirect moves the next hop of a
//!   destination.
//! * `net6_pmtu`: packet too big lowers the path MTU: the next echo goes
//!   in fragments of at most 1280 bytes.
//! * `net6_dad`: an address another host defends is given up and another
//!   formed.
//! * `net6_slirp`: an address from slirp's advertisement, its router,
//!   TCP to the host's service over IPv6. OPOS-METRIC `net_tcp`
//!   (slirp6).

use super::TestResult;
use super::net::{ask, peer, verdict};
use crate::arch::cpu;
use crate::drivers::net as dev;
use crate::net::{self, Pinger, TcpSocket, UdpSocket, config};
use crate::{fwcfg, time};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_net::stack::{Drop, EchoEvent, Error, Event, Family};
use opos_net::{IpAddr, Ipv4, Ipv6};

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const SLIRP_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x57];

fn a(s: &str) -> Ipv6 {
    Ipv6::parse(s).unwrap_or(Ipv6::UNSPECIFIED)
}

fn index_of(mac: [u8; 6]) -> Result<u32, String> {
    dev::interfaces().iter().find(|i| i.dev.mac() == mac).map(|i| i.index).ok_or_else(|| format!("no interface with MAC {}", dev::mac_string(&mac)))
}

/// The peer's interface, with the peer's queue emptied.
fn peer_side() -> Result<u32, String> {
    check!(fwcfg::has_flag("opos.netstep"), "not on the network step's machine (no opos.netstep)");
    let i = index_of(GUEST_MAC)?;
    let v = peer("drain 200", 60_000)?;
    check!(v.starts_with("drained "), "drain: the peer says {v:?}");
    Ok(i)
}

fn us_since(t: u64) -> u64 {
    time::ticks_to_us(cpu::rdtsc() - t).max(1)
}

/// The interface's ready address on `prefix`/64, waiting up to `ms`.
fn address_on(i: u32, prefix: Ipv6, ms: u64) -> Option<Ipv6> {
    let deadline = cpu::rdtsc() + time::us_to_ticks(ms * 1000);
    loop {
        if let Some((ip, _)) = net::addresses6(i).into_iter().find(|(ip, _)| ip.same_prefix(prefix, 64)) {
            return Some(ip);
        }
        if cpu::rdtsc() >= deadline {
            return None;
        }
        crate::sched::sleep_ms(20);
    }
}

/// `n` echoes of `size` bytes to `dst`: (sum, min, max) of their round
/// trips in µs.
fn pings(dst: Ipv6, n: u16, size: usize, timeout_ms: u64) -> Result<(u64, u64, u64), String> {
    let p = Pinger::open().map_err(|e| format!("echo socket: {e:?}"))?;
    let data: Vec<u8> = (0..size).map(|i| b'a' + (i % 23) as u8).collect();
    let (mut sum, mut min, mut max) = (0, u64::MAX, 0);
    for seq in 0..n {
        let t = cpu::rdtsc();
        p.send(dst, seq, &data, false).map_err(|e| format!("echo {seq} to {dst}: {e:?}"))?;
        match p.recv(timeout_ms) {
            Some(EchoEvent::Reply { from, seq: s, data: d, .. }) => {
                check!(from == IpAddr::V6(dst) && s == seq && d == data, "echo {seq} to {dst}: a reply from {from}, sequence {s}, {} bytes", d.len());
                let us = us_since(t);
                sum += us;
                min = min.min(us);
                max = max.max(us);
            }
            other => return Err(format!("echo {seq} to {dst}: {other:?}")),
        }
    }
    Ok((sum, min, max))
}

fn e(what: &str) -> impl Fn(Error) -> String + '_ {
    move |err| format!("{what}: {err:?}")
}

// -------------------------------------------------------------- tests ----

pub fn net6_link_local() -> TestResult {
    let secret = config::ipv6_secret();
    check!(secret != [0; 32] && config::ipv6_secret() == secret, "the stable secret is not kept");
    for d in dev::interfaces() {
        let ll = address_on(d.index, a("fe80::"), 15_000).ok_or_else(|| format!("{}: no link-local address", d.name))?;
        // RFC 7217: not the MAC address's EUI-64.
        let mac = d.dev.mac();
        check!(ll.0[8..] != [mac[0] ^ 2, mac[1], mac[2], 0xFF, 0xFE, mac[3], mac[4], mac[5]], "{}: {ll} is formed from the MAC address", d.name);
        let src = net::with(|s, _, _| s.source_address(IpAddr::V6(a("fe80::99")))).flatten();
        check!(src.is_some_and(|x| x.v6().is_some_and(|v| v.is_link_local())), "source toward fe80::99: {src:?}");
    }
    let lo = net::with(|s, _, _| s.source_address(IpAddr::V6(Ipv6::LOCALHOST))).flatten();
    check!(lo == Some(IpAddr::V6(Ipv6::LOCALHOST)), "source toward ::1: {lo:?}");
    Ok(())
}

pub fn net6_loopback() -> TestResult {
    let (sum, min, max) = pings(Ipv6::LOCALHOST, 50, 56, 2_000)?;
    kprintln!("OPOS-METRIC net_ping target=loopback6 len=56 n=50 avg_us={} min_us={min} max_us={max}", sum / 50);
    // A large echo: fragmented and reassembled on loopback.
    pings(Ipv6::LOCALHOST, 2, 30_000, 2_000)?;
    // UDP over ::1, and a dual-stack socket hearing IPv4.
    let s6 = UdpSocket::open_in(Family::V6 { only: true }).map_err(e("open"))?;
    let p6 = s6.bind(Ipv6::LOCALHOST, 0).map_err(e("bind"))?.port;
    let dual = UdpSocket::open_in(Family::V6 { only: false }).map_err(e("open"))?;
    let pd = dual.bind(Ipv6::UNSPECIFIED, 0).map_err(e("bind"))?.port;
    let c6 = UdpSocket::open_in(Family::V6 { only: true }).map_err(e("open"))?;
    let c4 = UdpSocket::open().map_err(e("open"))?;
    for k in 0..20u32 {
        c6.send_to(Ipv6::LOCALHOST, p6, &k.to_be_bytes()).map_err(e("send"))?;
        let d = s6.recv(2_000).map_err(e("recv"))?;
        check!(d.data == k.to_be_bytes() && d.from == IpAddr::V6(Ipv6::LOCALHOST), "datagram {k}: {d:?}");
    }
    c4.send_to(Ipv4::LOCALHOST, pd, b"four").map_err(e("send"))?;
    let d = dual.recv(2_000).map_err(e("recv"))?;
    check!(d.data == b"four" && d.from == IpAddr::V4(Ipv4::LOCALHOST), "IPv4 to the dual-stack socket: {d:?}");
    c6.send_to(Ipv6::LOCALHOST, pd, b"six").map_err(e("send"))?;
    let d = dual.recv(2_000).map_err(e("recv"))?;
    check!(d.data == b"six" && d.from == IpAddr::V6(Ipv6::LOCALHOST), "IPv6 to the dual-stack socket: {d:?}");
    // A closed port: the sender hears of it.
    c6.send_to(Ipv6::LOCALHOST, 9, b"x").map_err(e("send"))?;
    let r = c6.recv(2_000);
    check!(r == Err(Error::ConnectionReset { from: IpAddr::V6(Ipv6::LOCALHOST) }), "after a datagram to a closed port: {r:?}");
    // TCP: a dual-stack listener, connections over ::1 and 127.0.0.1.
    let l = TcpSocket::open_in(Family::V6 { only: false }).map_err(e("open"))?;
    let port = l.bind(Ipv6::UNSPECIFIED, 0).map_err(e("bind"))?.port;
    l.listen(4).map_err(e("listen"))?;
    for v6 in [true, false] {
        let c = if v6 { TcpSocket::open_in(Family::V6 { only: true }) } else { TcpSocket::open() }.map_err(e("open"))?;
        let to: IpAddr = if v6 { Ipv6::LOCALHOST.into() } else { Ipv4::LOCALHOST.into() };
        c.connect(to, port, 5_000).map_err(e("connect"))?;
        let (b, from) = l.accept(5_000).map_err(e("accept"))?;
        check!(from.addr == to, "accepted from {from}");
        // Less than the buffers hold: nothing reads until it is all sent.
        let data: Vec<u8> = (0..40_000u32).map(|k| (k * 7) as u8).collect();
        c.send_all(&data, 10_000).map_err(e("send"))?;
        c.shutdown().map_err(e("shutdown"))?;
        let got = b.recv_to_end(data.len() + 1, 10_000).map_err(e("recv"))?;
        check!(got == data, "{} bytes came of {}", got.len(), data.len());
        if v6 {
            let mss = c.info().map_or(0, |i| i.mss);
            check!(mss == 65_535 - 60, "MSS over ::1: {mss}");
        }
    }
    Ok(())
}

pub fn net6_slaac() -> TestResult {
    let i = peer_side()?;
    let seq = net::event_seq();
    let v = peer("ra6 2001:db8:1::", 30_000)?;
    let addr = v.strip_prefix("dad ").and_then(|r| r.split(' ').next()).and_then(Ipv6::parse).ok_or_else(|| format!("ra6: the peer says {v:?}"))?;
    check!(v.ends_with(" 3"), "ra6: three probes expected: {v:?}");
    let ready = net::wait_event(seq, 5_000, |e| matches!(e, Event::Address6Ready { iface, addr: x } if *iface == i && *x == addr));
    check!(ready.is_some(), "{addr} never became ready");
    check!(net::addresses6(i).iter().any(|x| *x == (addr, 64)), "addresses: {:?}", net::addresses6(i));
    let dns = net::dns_servers();
    check!(dns.contains(&IpAddr::V6(a("2001:db8:1::53"))), "DNS servers: {dns:?}");
    // dnsapi's view (afd::RESOLVER): the RDNSS server on this interface,
    // after its IPv4 ones, and the new address among the computer's.
    let r = net::resolver_info();
    let servers: Vec<(u32, u32, [u8; 16])> = r.server[..r.servers as usize].iter().map(|x| (x.iface, x.family, x.addr)).collect();
    let k6 = servers.iter().position(|x| *x == (i, 23, a("2001:db8:1::53").0));
    check!(k6.is_some_and(|k| servers[..k].iter().filter(|x| x.0 == i).all(|x| x.1 == 2)), "resolver servers: {servers:?}");
    check!(r.address[..r.addresses as usize].iter().any(|x| x.iface == i && x.family == 23 && x.addr[..8] == a("2001:db8:1::").0[..8]), "resolver addresses lack 2001:db8:1::/64");
    check!(r.address[..r.addresses as usize].iter().any(|x| x.family == 23 && x.addr == Ipv6::LOCALHOST.0 && x.flags & opos_winabi::afd::ADDRESS_LOOPBACK != 0), "resolver addresses lack ::1");
    let (routers, mtu) = net::with(|s, _, _| s.interface(i).map(|f| (f.v6.routers.iter().map(|r| r.addr).collect::<Vec<_>>(), f.v6.mtu))).flatten().ok_or("no interface")?;
    check!(routers == [a("fe80::1")] && mtu == 1500, "routers {routers:?}, MTU {mtu}");
    let src = net::with(|s, _, _| s.source_address(IpAddr::V6(a("2001:db8:9::1")))).flatten();
    check!(src == Some(IpAddr::V6(addr)), "source toward 2001:db8:9::1: {src:?}");
    Ok(())
}

/// The peer's interface with an address on 2001:db8:1::/64.
fn advertised() -> Result<(u32, Ipv6), String> {
    let i = peer_side()?;
    if let Some(g) = address_on(i, a("2001:db8:1::"), 0) {
        return Ok((i, g));
    }
    net6_slaac()?;
    Ok((i, address_on(i, a("2001:db8:1::"), 0).ok_or("no address after the advertisement")?))
}

pub fn net6_ping_both_ways() -> TestResult {
    let _ = advertised()?;
    let peer6 = a("2001:db8:1::1");
    ask("echo6 28");
    let (sum, min, max) = pings(peer6, 20, 56, 5_000)?;
    pings(peer6, 2, 4000, 5_000)?;
    let u = UdpSocket::open_in(Family::V6 { only: true }).map_err(e("open"))?;
    for (k, len) in [10usize, 1400, 1452, 5000, 9000, 20_000].into_iter().enumerate() {
        let data: Vec<u8> = (0..len).map(|j| (j * 3 + k) as u8).collect();
        u.send_to(peer6, 7, &data).map_err(e("send"))?;
        let d = u.recv(5_000).map_err(|err| format!("UDP echo of {len} bytes: {err:?}"))?;
        check!(d.data == data && d.from == IpAddr::V6(peer6) && d.port == 7, "UDP echo of {len} bytes: {} bytes from {}:{}", d.data.len(), d.from, d.port);
    }
    let v = verdict(30_000)?;
    check!(v == "served 28", "echo6: the peer says {v:?}");
    kprintln!("OPOS-METRIC net_ping target=peer6 len=56 n=20 avg_us={} min_us={min} max_us={max}", sum / 20);
    let v = peer("ping6-guest 10 56", 60_000)?;
    check!(v.starts_with("replied 10 "), "ping6-guest: the peer says {v:?}");
    let v = peer("ping6-guest 2 3000", 60_000)?;
    check!(v.starts_with("replied 2 "), "ping6-guest of 3000 bytes: the peer says {v:?}");
    Ok(())
}

/// Byte `i` of the peer's fragmented datagrams.
fn frag_byte(i: usize) -> u8 {
    (i * 7 + 3 + i / 509) as u8
}

pub fn net6_fragments() -> TestResult {
    let _ = advertised()?;
    let u = UdpSocket::open_in(Family::V6 { only: true }).map_err(e("open"))?;
    let port = u.bind(Ipv6::UNSPECIFIED, 0).map_err(e("bind"))?.port;
    for mode in ["forward", "reverse"] {
        let v = peer(&format!("frags6 {mode} 5000 {port}"), 30_000)?;
        check!(v == "sent 5 fragments", "frags6 {mode}: the peer says {v:?}");
        let d = u.recv(5_000).map_err(|err| format!("{mode}: {err:?}"))?;
        check!(d.data.len() == 5000 && d.data.iter().enumerate().all(|(k, &b)| b == frag_byte(k)), "{mode}: {} bytes, or not the peer's", d.data.len());
    }
    let before = net::with(|s, _, _| s.stats.dropped(Drop::ReassemblyOverlap)).unwrap_or(0);
    let v = peer(&format!("frags6 overlap 5000 {port}"), 30_000)?;
    check!(v == "sent 6 fragments", "frags6 overlap: the peer says {v:?}");
    let r = u.recv(1_500);
    check!(r == Err(Error::WouldBlock), "overlapping fragments: {r:?}");
    let after = net::with(|s, _, _| s.stats.dropped(Drop::ReassemblyOverlap)).unwrap_or(0);
    check!(after > before, "no overlap counted");
    Ok(())
}

pub fn net6_unreachable() -> TestResult {
    let (_, g) = advertised()?;
    let dst = a("2001:db8:1::99");
    ask("ns6-silent 6000");
    let p = Pinger::open().map_err(e("echo socket"))?;
    let t = cpu::rdtsc();
    p.send(dst, 1, b"anyone?", false).map_err(e("send"))?;
    let r = p.recv(6_000);
    let ms = us_since(t) / 1000;
    match r {
        Some(EchoEvent::Error { from, kind: 1, code: 3, seq: 1 }) => check!(from == IpAddr::V6(g), "address unreachable from {from}"),
        other => return Err(format!("echo to {dst}: {other:?}")),
    }
    // Three solicitations a second apart, then the error.
    check!((2_500..4_500).contains(&ms), "address unreachable after {ms} ms");
    let v = verdict(15_000)?;
    check!(v == format!("ignored 3 for {dst}"), "ns6-silent: the peer says {v:?}");
    Ok(())
}

pub fn net6_redirect() -> TestResult {
    let (i, _) = advertised()?;
    let dest = a("2001:db8:9::5");
    ask("redirect6 2001:db8:9::5");
    pings(dest, 1, 32, 5_000)?;
    // The redirect is handled by the time the next echo goes.
    crate::sched::sleep_ms(200);
    pings(dest, 1, 32, 5_000)?;
    let v = verdict(30_000)?;
    check!(v == "redirected", "redirect6: the peer says {v:?}");
    let hop = net::with(|s, _, _| s.interface(i).and_then(|f| f.v6.redirects.get(&dest).copied())).flatten();
    check!(hop == Some(a("fe80::2")), "next hop of {dest}: {hop:?}");
    Ok(())
}

pub fn net6_pmtu() -> TestResult {
    let _ = advertised()?;
    let dest = a("2001:db8:9::6");
    ask("ptb6 2001:db8:9::6 1280");
    let p = Pinger::open().map_err(e("echo socket"))?;
    let data: Vec<u8> = (0..1400).map(|k| k as u8).collect();
    p.send(dest, 1, &data, false).map_err(e("send"))?;
    // Packet too big: nothing comes back for this one (the socket may
    // hear of the error).
    let _ = p.recv(1_000);
    p.send(dest, 2, &data, false).map_err(e("send"))?;
    match p.recv(5_000) {
        Some(EchoEvent::Reply { seq: 2, data: d, .. }) if d == data => {}
        other => return Err(format!("the second echo: {other:?}")),
    }
    let v = verdict(30_000)?;
    let max: usize = v.split(" max ").nth(1).and_then(|m| m.parse().ok()).unwrap_or(usize::MAX);
    check!(v.starts_with("fragments 2 ") && max <= 1280, "ptb6: the peer says {v:?}");
    Ok(())
}

pub fn net6_dad() -> TestResult {
    let i = peer_side()?;
    let seq = net::event_seq();
    let v = peer("dad6-defend 2001:db8:2::", 30_000)?;
    let words: Vec<&str> = v.split(' ').collect();
    check!(words.len() == 4 && words[0] == "defended" && words[2] == "then", "dad6-defend: the peer says {v:?}");
    let (first, second) = (Ipv6::parse(words[1]).ok_or("bad address")?, Ipv6::parse(words[3]).ok_or("bad address")?);
    let dup = net::wait_event(seq, 2_000, |e| matches!(e, Event::Duplicate6 { iface, addr, in_use: false } if *iface == i && *addr == first));
    check!(dup.is_some(), "no duplicate reported for {first}");
    let ready = net::wait_event(seq, 6_000, |e| matches!(e, Event::Address6Ready { iface, addr } if *iface == i && *addr == second));
    check!(ready.is_some(), "{second} never became ready");
    check!(!net::addresses6(i).iter().any(|x| x.0 == first), "{first} is still used");
    Ok(())
}

pub fn net6_slirp() -> TestResult {
    let i = index_of(SLIRP_MAC)?;
    // slirp answers the router solicitation sent at boot.
    let addr = address_on(i, a("fec0::"), 30_000).ok_or_else(|| format!("no address from slirp's advertisement: {:?}", net::addresses6(i)))?;
    // (This QEMU's slirp advertises no DNS server: its DHCP lease names
    // one.)
    let routers = net::with(|s, _, _| s.interface(i).map(|f| f.v6.routers.len())).flatten().unwrap_or(0);
    check!(routers == 1, "{routers} routers on slirp's link");
    let host = a("fec0::2");
    let src = net::with(|s, _, _| s.source_address(IpAddr::V6(host))).flatten();
    check!(src == Some(IpAddr::V6(addr)), "source toward {host}: {src:?}");
    let port: u16 = fwcfg::value("opos.tcpsvc6").and_then(|p| p.parse().ok()).ok_or("no opos.tcpsvc6")?;
    // Echo, through slirp to the host's [::1].
    let s = TcpSocket::open_in(Family::V6 { only: true }).map_err(e("open"))?;
    s.set_nodelay(true).map_err(e("nodelay"))?;
    s.connect(host, port, 10_000).map_err(e("connect"))?;
    let mut sent = b"echo\n".to_vec();
    s.send_all(&sent, 5_000).map_err(e("send"))?;
    sent.clear();
    for k in 0..20 {
        let line = format!("line {k} over IPv6 through slirp\n");
        s.send_all(line.as_bytes(), 5_000).map_err(e("send"))?;
        sent.extend_from_slice(line.as_bytes());
    }
    let big: Vec<u8> = (0..100_000usize).map(|k| (k.wrapping_mul(31) ^ (k >> 9)) as u8).collect();
    s.send_all(&big, 10_000).map_err(e("send 100,000 bytes"))?;
    sent.extend_from_slice(&big);
    s.shutdown().map_err(e("shutdown"))?;
    let back = s.recv_to_end(sent.len() + 1, 30_000).map_err(e("echo"))?;
    check!(back == sent, "echo: {} bytes back of {}", back.len(), sent.len());
    let mss = s.info().map_or(0, |i| i.mss);
    check!(mss > 1000 && mss <= 1500 - 60, "MSS {mss}");
    drop(s);
    // 16 MiB from the host.
    const LEN: usize = 16 << 20;
    let s = TcpSocket::open_in(Family::V6 { only: true }).map_err(e("open"))?;
    s.connect(host, port, 10_000).map_err(e("connect"))?;
    s.send_all(format!("source {LEN}\n").as_bytes(), 5_000).map_err(e("send source"))?;
    let t = cpu::rdtsc();
    let mut buf = alloc::vec![0u8; 65_536];
    let mut k = 0;
    loop {
        match s.recv(&mut buf, 30_000) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(at) = buf[..n].iter().enumerate().position(|(j, &b)| b != ((k + j).wrapping_mul(31) ^ ((k + j) >> 9)) as u8) {
                    return Err(format!("source: byte {} differs", k + at));
                }
                k += n;
                check!(k <= LEN, "source: more than {LEN} bytes");
            }
            Err(err) => return Err(format!("source at {k}: {err:?}")),
        }
    }
    let us = us_since(t);
    check!(k == LEN, "source: {k} bytes of {LEN}");
    let centi = LEN as u64 * 100 / us;
    kprintln!("OPOS-METRIC net_tcp target=slirp6 in_mbps={}.{:02} len={LEN}", centi / 100, centi % 100);
    Ok(())
}
