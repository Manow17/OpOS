//! Self-tests of the protocol stack (Phase 6 piece 2), run by the
//! harness's network step (`opos.netstep`): one device on the harness's
//! frame-level peer (192.0.2.0/24: the peer is 192.0.2.1, the router and
//! DHCP server), one on QEMU's user-mode network (slirp: 10.0.2.0/24, the
//! host's 127.0.0.1 at 10.0.2.2, where the harness runs a UDP echo
//! service on the port `opos.udpecho` names).
//!
//! * `net_stack_interfaces`: loopback and both devices, their LUIDs, GUIDs
//!   and registry entries.
//! * `net_loopback`: ping 127.0.0.1, UDP between two sockets, a 60,000-byte
//!   datagram, port unreachable on loopback. OPOS-METRIC `net_ping` and
//!   `net_udp_rr` (loopback).
//! * `net_udp_buffer_charge`: a UDP endpoint is charged for what its
//!   SO_RCVBUF lets it hold, and for what it still holds once that is
//!   made smaller.
//! * `net_dhcp_lease`: a lease from the peer; the address, route and the
//!   registry values. OPOS-METRIC `net_dhcp` (peer).
//! * `net_arp_both_ways`: the guest resolves the peer, the peer resolves
//!   the guest, a reply nobody asked for is not cached.
//! * `net_ping_both_ways`: echoes both ways, small and fragmented.
//!   OPOS-METRIC `net_ping` (peer).
//! * `net_udp_echo`: request and response round trips, and datagrams of up
//!   to 65,507 bytes through the peer's echo. OPOS-METRIC `net_udp_rr`.
//! * `net_fragments`: the peer's fragments forward, reverse, shuffled and
//!   duplicated are reassembled; overlapping ones drop the datagram.
//! * `net_icmp_errors`: port and protocol unreachable sent, rate-limited,
//!   and received (the socket hears of it).
//! * `net_arp_conflict`: an offered address another host answers for is
//!   declined.
//! * `net_dhcp_lease_times`: a lease of ten seconds renewed at T1, rebound
//!   at T2 when the server ignores renewals, lost at expiry when it says
//!   nothing, and lost to a NAK.
//! * `net_dhcp_init_reboot`: the link down and up: INIT-REBOOT asks for
//!   the last address.
//! * `net_slirp`: a lease of 10.0.2.15 from slirp, UDP to the host's echo
//!   service through 10.0.2.2, ping of the gateway. OPOS-METRIC `net_dhcp`,
//!   `net_udp_rr` and `net_ping` (slirp).

use super::TestResult;
use super::net::{ask, peer, verdict};
use crate::arch::cpu;
use crate::drivers::net as dev;
use crate::io::Irp;
use crate::net::{self, Pinger, UdpSocket, afd, config};
use crate::{fwcfg, time};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_net::stack::{Drop, EchoEvent, Error, Event, UDP_RCVBUF_MAX, udp_memory};
use opos_net::{Ipv4, SockAddr};
use opos_winabi::afd as abi;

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
const PEER_MAC: [u8; 6] = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x01];
const PEER_IP: Ipv4 = Ipv4::new(192, 0, 2, 1);
const GUEST_IP: Ipv4 = Ipv4::new(192, 0, 2, 15);
const SLIRP_IP: Ipv4 = Ipv4::new(10, 0, 2, 15);
const SLIRP_HOST: Ipv4 = Ipv4::new(10, 0, 2, 2);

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

fn ms_since(t: u64) -> u64 {
    time::ticks_to_us(cpu::rdtsc() - t) / 1000
}

/// Takes a lease of 192.0.2.15 from the peer (of `secs`, with T1 and T2),
/// starting the client afresh; returns the milliseconds to the lease.
fn take_lease(i: u32, terms: &str) -> Result<u64, String> {
    net::with(|s, _, _| s.forget_dhcp_address(i));
    let seq = net::event_seq();
    let t = cpu::rdtsc();
    // Both under the lock: a client that is looking for a lease already (after
    // a NAK) could get the peer's offer in between and ask for it, and the
    // peer would answer that instead of the client started afresh.
    net::with(|s, d, now| {
        ask(&format!("dhcp lease {terms}"));
        s.restart_dhcp(now, d, i);
    });
    let v = verdict(90_000)?;
    check!(v.starts_with("leased 192.0.2.15 for ") && v.ends_with("after DISCOVER"), "dhcp lease {terms}: the peer says {v:?}");
    let e = net::wait_event(seq, 15_000, |e| matches!(e, Event::Leased { iface, renewed: false, .. } if *iface == i));
    check!(e.is_some(), "no lease within 15 s of the peer's ACK");
    Ok(ms_since(t))
}

/// For the TCP tests: the peer's queue emptied and 192.0.2.15 leased.
pub(super) fn peer_ready() -> Result<(), String> {
    let i = peer_side()?;
    leased(i)
}

/// Makes sure the peer's interface holds 192.0.2.15 with a long lease.
fn leased(i: u32) -> Result<(), String> {
    let long = net::with(|s, _, _| s.interface(i).and_then(|f| f.lease.as_ref()).is_some_and(|l| l.addr == GUEST_IP && l.lease_s >= 3600)).unwrap_or(false);
    if !long || net::address(i).map(|a| a.0) != Some(GUEST_IP) {
        take_lease(i, "3600")?;
    }
    Ok(())
}

fn us_of(t: u64) -> u64 {
    time::ticks_to_us(cpu::rdtsc() - t)
}

struct Rtt {
    sum: u64,
    min: u64,
    max: u64,
    n: u64,
}

impl Rtt {
    fn new() -> Rtt {
        Rtt { sum: 0, min: u64::MAX, max: 0, n: 0 }
    }

    fn add(&mut self, us: u64) {
        self.sum += us;
        self.min = self.min.min(us);
        self.max = self.max.max(us);
        self.n += 1;
    }

    fn show(&self) -> String {
        format!("n={} avg_us={} min_us={} max_us={}", self.n, self.sum / self.n.max(1), self.min, self.max)
    }
}

/// `n` echoes of `size` bytes to `dst`, one at a time.
fn pings(dst: Ipv4, n: u16, size: usize, timeout_ms: u64) -> Result<Rtt, String> {
    let p = Pinger::open().map_err(|e| format!("echo socket: {e:?}"))?;
    let data: Vec<u8> = (0..size).map(|i| b'a' + (i % 23) as u8).collect();
    let mut rtt = Rtt::new();
    for seq in 0..n {
        let t = cpu::rdtsc();
        p.send(dst, seq, &data, false).map_err(|e| format!("echo {seq} to {dst}: {e:?}"))?;
        match p.recv(timeout_ms) {
            Some(EchoEvent::Reply { from, seq: s, data: d, ttl }) => {
                check!(from == opos_net::IpAddr::V4(dst) && s == seq && d == data, "echo {seq} to {dst}: a reply from {from}, sequence {s}, {} bytes (TTL {ttl})", d.len());
                rtt.add(us_of(t));
            }
            other => return Err(format!("echo {seq} to {dst}: {other:?}")),
        }
    }
    Ok(rtt)
}

// -------------------------------------------------------------- tests ----

pub fn net_stack_interfaces() -> TestResult {
    let ids = net::identities();
    if let Some(n) = fwcfg::value("opos.expect_nics") {
        check!(ids.len() == 1 + n.parse::<usize>().unwrap_or(0), "{} interfaces with loopback, expected {n} and loopback", ids.len());
    }
    let lo = ids.first().ok_or("no loopback interface")?;
    check!(lo.index == 1 && lo.name == "Loopback Pseudo-Interface 1" && lo.luid == 24 << 48, "loopback: {lo:?}");
    check!(net::address(1) == Some((Ipv4::LOCALHOST, 8)), "loopback address {:?}", net::address(1));
    for (k, id) in ids.iter().enumerate().skip(1) {
        let name = if k == 1 { String::from("Ethernet") } else { format!("Ethernet {k}") };
        check!(id.index == k as u32 + 1 && id.name == name, "interface {k}: {} {:?}", id.index, id.name);
        let g = id.guid.as_bytes();
        check!(g.len() == 38 && g[0] == b'{' && g[37] == b'}' && [9, 14, 19, 24].iter().all(|&p| g[p] == b'-'), "GUID {}", id.guid);
        check!(id.guid[1..37].bytes().all(|c| c == b'-' || c.is_ascii_hexdigit() && !c.is_ascii_lowercase()), "GUID {} is not upper-case hex", id.guid);
        check!(id.guid.as_bytes()[15] == b'4', "GUID {} is not a random (version 4) one", id.guid);
        check!(id.luid >> 48 == 6 && (id.luid >> 24) & 0xFF_FFFF >= 32768, "LUID {:#x}", id.luid);
        // The registry has it where Windows keeps it.
        let (luid_index, if_type) = config::class_entry(&id.guid).ok_or_else(|| format!("no class key for {}", id.guid))?;
        check!(if_type == 6 && u64::from(luid_index) == (id.luid >> 24) & 0xFF_FFFF, "class key: index {luid_index}, type {if_type}");
        check!(config::connection_name(&id.guid).as_deref() == Some(name.as_str()), "connection name {:?}", config::connection_name(&id.guid));
        check!(config::read(&id.guid, "EnableDHCP").as_deref() == Some("1"), "EnableDHCP {:?}", config::read(&id.guid, "EnableDHCP"));
        kprintln!("  {} {}: LUID {:#x}, GUID {}", id.index, id.name, id.luid, id.guid);
    }
    let guids: Vec<&String> = ids.iter().map(|i| &i.guid).collect();
    check!(guids.iter().enumerate().all(|(k, g)| !guids[..k].contains(g)), "two interfaces share a GUID");
    // Each device's driver is the model the harness gave it.
    for (mac, key) in [(GUEST_MAC, "opos.peer_model"), (SLIRP_MAC, "opos.slirp_model")] {
        let i = dev::interfaces().into_iter().find(|i| i.dev.mac() == mac).ok_or("an interface is missing")?;
        if let Some(model) = fwcfg::value(key) {
            check!(i.dev.describe().starts_with(model), "{}: {} (expected {model})", i.name, i.dev.describe());
        }
    }
    Ok(())
}

pub fn net_loopback() -> TestResult {
    let rtt = pings(Ipv4::LOCALHOST, 200, 32, 2_000)?;
    pings(Ipv4::new(127, 1, 2, 3), 3, 1000, 2_000)?;
    kprintln!("OPOS-METRIC net_ping target=loopback len=32 {}", rtt.show());
    // UDP between two sockets.
    let a = UdpSocket::open().map_err(|e| format!("{e:?}"))?;
    let b = UdpSocket::open().map_err(|e| format!("{e:?}"))?;
    let ap = a.bind(Ipv4::LOCALHOST, 0).map_err(|e| format!("bind: {e:?}"))?.port;
    let bp = b.bind(Ipv4::UNSPECIFIED, 0).map_err(|e| format!("bind: {e:?}"))?.port;
    check!(ap >= 49152 && bp >= 49152 && ap != bp, "ephemeral ports {ap} and {bp}");
    let mut rr = Rtt::new();
    for k in 0..500u32 {
        let t = cpu::rdtsc();
        b.send_to(Ipv4::LOCALHOST, ap, &k.to_be_bytes()).map_err(|e| format!("send: {e:?}"))?;
        let d = a.recv(2_000).map_err(|e| format!("request {k}: {e:?}"))?;
        check!(d.data == k.to_be_bytes() && d.port == bp && d.from == opos_net::IpAddr::V4(Ipv4::LOCALHOST), "request {k}: {d:?}");
        a.send_to(d.from, d.port, &d.data).map_err(|e| format!("reply: {e:?}"))?;
        let r = b.recv(2_000).map_err(|e| format!("response {k}: {e:?}"))?;
        check!(r.data == k.to_be_bytes() && r.port == ap, "response {k}: {r:?}");
        rr.add(us_of(t));
    }
    kprintln!("OPOS-METRIC net_udp_rr target=loopback len=4 {}", rr.show());
    // The largest datagram, whole.
    let big: Vec<u8> = (0..65_507u32).map(|i| (i * 3 + i / 256) as u8).collect();
    b.send_to(Ipv4::LOCALHOST, ap, &big).map_err(|e| format!("send: {e:?}"))?;
    let d = a.recv(5_000).map_err(|e| format!("65,507 bytes: {e:?}"))?;
    check!(d.data == big, "the 65,507-byte datagram came back as {} bytes", d.data.len());
    check!(b.send_to(Ipv4::LOCALHOST, ap, &[0; 65_508]) == Err(Error::MessageSize), "65,508 bytes were sent");
    // A closed port answers with port unreachable, which the sender hears.
    b.send_to(Ipv4::LOCALHOST, 9, b"anyone?").map_err(|e| format!("send: {e:?}"))?;
    let r = b.recv(2_000);
    check!(r == Err(Error::ConnectionReset { from: opos_net::IpAddr::V4(Ipv4::LOCALHOST) }), "after a datagram to a closed port: {r:?}");
    Ok(())
}

pub fn net_udp_buffer_charge() -> TestResult {
    const SIZE: usize = 60_000;
    const COUNT: usize = 40;
    let status = |what: &'static str| move |e| format!("{what}: status {e:#x}");
    let open = || afd::open(abi::OpenPacket { family: abi::AF_INET, kind: abi::SOCK_DGRAM, protocol: 0, flags: 0 }, false, None).map_err(status("open"));
    let before = afd::charged_pages();
    let (to, from) = (open()?, open()?);
    let default = afd::charged_pages();
    let at = to.bind(afd::sockaddr(SockAddr::v4(Ipv4::LOCALHOST, 0), abi::AF_INET, 0).bytes()).map_err(status("bind"))?;
    // The largest there is, then as much as another socket sends.
    to.set_option(abi::OPT_RCVBUF, -1).map_err(status("SO_RCVBUF -1"))?;
    let grown = afd::charged_pages() - default;
    let usual = udp_memory(afd::DEFAULT_BUFFER as usize);
    check!(grown as usize == (udp_memory(UDP_RCVBUF_MAX) - usual) / 4096, "SO_RCVBUF -1 charged {grown} pages");
    for _ in 0..COUNT {
        from.send(&Irp::detached(&from.io, 0), 0, alloc::vec![7u8; SIZE], Some(at.bytes()), false).map_err(status("send"))?;
    }
    let mut tries = 0;
    while to.get_option(abi::OPT_READABLE).map_err(status("FIONREAD"))? as usize != SIZE * COUNT {
        check!(tries < 500, "{COUNT} datagrams of {SIZE} bytes did not all arrive");
        tries += 1;
        crate::sched::sleep_ms(10);
    }
    // Made 0: what is held stays, and stays charged, until received.
    to.set_option(abi::OPT_RCVBUF, 0).map_err(status("SO_RCVBUF 0"))?;
    let least = default - ((usual - udp_memory(0)) / 4096) as u64;
    for left in (0..COUNT).rev() {
        let charged = afd::charged_pages();
        check!(charged >= before + ((left + 1) * SIZE / 4096) as u64, "{charged} pages charged (before {before}) with {} datagrams held", left + 1);
        let args = afd::RecvArgs { flags: 0, len: SIZE, addr: 0, addr_len: 0, message: 0, vector: None, overlapped: false };
        match to.recv(&Irp::detached(&to.io, SIZE), args).map_err(status("recv"))? {
            afd::Outcome::Data { data, .. } => check!(data.len() == SIZE, "a datagram of {} bytes", data.len()),
            _ => return Err(format!("a receive waits with {} datagrams held", left + 1)),
        }
    }
    let charged = afd::charged_pages();
    check!(charged == least, "{charged} pages charged with SO_RCVBUF 0 and nothing held, not {least}");
    core::mem::drop((to, from));
    let charged = afd::charged_pages();
    check!(charged == before, "{charged} pages charged once closed, {before} before");
    Ok(())
}

pub fn net_dhcp_lease() -> TestResult {
    let i = peer_side()?;
    let ms = take_lease(i, "3600")?;
    check!(net::address(i) == Some((GUEST_IP, 24)), "address {:?}", net::address(i));
    let (gw, lease) = net::with(|s, _, _| {
        let gw = s.routes().iter().find(|r| r.iface == i && r.prefix == 0).and_then(|r| r.gateway);
        (gw, s.interface(i).and_then(|f| f.lease.clone()))
    })
    .ok_or("no stack")?;
    check!(gw == Some(PEER_IP), "default route through {gw:?}");
    let l = lease.ok_or("no lease kept")?;
    check!(l.server == PEER_IP && l.dns == [PEER_IP] && l.domain == b"opos.test" && l.lease_s == 3600 && l.t1_s == 1800 && l.t2_s == 3150, "lease {l:?}");
    // The registry has it under Windows's names.
    let id = net::identities().into_iter().find(|x| x.index == i).ok_or("no identity")?;
    for (name, want) in [("DhcpIPAddress", "192.0.2.15"), ("DhcpSubnetMask", "255.255.255.0"), ("DhcpServer", "192.0.2.1"), ("DhcpDefaultGateway", "192.0.2.1"), ("DhcpNameServer", "192.0.2.1"), ("DhcpDomain", "opos.test"), ("Lease", "3600")] {
        let got = config::read(&id.guid, name);
        check!(got.as_deref() == Some(want), "{name} is {got:?}, expected {want:?}");
    }
    let t = |n: &str| config::read(&id.guid, n).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    check!(t("T1") == t("LeaseObtainedTime") + 1800 && t("T2") == t("LeaseObtainedTime") + 3150 && t("LeaseTerminatesTime") == t("LeaseObtainedTime") + 3600, "lease times {} {} {} {}", t("LeaseObtainedTime"), t("T1"), t("T2"), t("LeaseTerminatesTime"));
    check!(t("LeaseObtainedTime") > 1_700_000_000, "LeaseObtainedTime {}", t("LeaseObtainedTime"));
    kprintln!("OPOS-METRIC net_dhcp target=peer ms={ms} (DISCOVER to lease, with three ARP probes a second apart)");
    Ok(())
}

pub fn net_arp_both_ways() -> TestResult {
    let i = peer_side()?;
    leased(i)?;
    // The guest resolves the peer.
    net::with(|s, _, _| s.remove_neighbour(i, PEER_IP));
    ask("serve 1");
    pings(PEER_IP, 1, 8, 5_000)?;
    let v = verdict(30_000)?;
    check!(v == "served 1", "serve: the peer says {v:?}");
    let known = net::with(|s, _, _| s.interface(i).and_then(|f| f.arp.get(PEER_IP)).map(|e| e.mac)).flatten();
    check!(known == Some(PEER_MAC), "the peer's entry: {known:?}");
    // The peer resolves the guest.
    let v = peer("arp-ask", 30_000)?;
    check!(v == "is-at 52:54:00:12:34:56", "arp-ask: the peer says {v:?}");
    // A reply nobody asked for makes no entry.
    let stranger = Ipv4::new(192, 0, 2, 77);
    let v = peer("arp-unsolicited 192.0.2.77", 30_000)?;
    check!(v == "sent", "the peer says {v:?}");
    crate::sched::sleep_ms(200);
    let poisoned = net::with(|s, _, _| s.interface(i).is_some_and(|f| f.arp.get(stranger).is_some())).unwrap_or(true);
    check!(!poisoned, "an unsolicited reply made an entry for {stranger}");
    Ok(())
}

pub fn net_ping_both_ways() -> TestResult {
    let i = peer_side()?;
    leased(i)?;
    ask("serve 103");
    let rtt = pings(PEER_IP, 100, 56, 5_000)?;
    // Large echoes go and come back in fragments.
    pings(PEER_IP, 3, 4000, 5_000)?;
    let v = verdict(60_000)?;
    check!(v == "served 103", "serve: the peer says {v:?}");
    kprintln!("OPOS-METRIC net_ping target=peer len=56 {}", rtt.show());
    let v = peer("ping-guest 20 56", 60_000)?;
    check!(v.starts_with("replied 20 "), "ping-guest: the peer says {v:?}");
    let v2 = peer("ping-guest 3 6000", 60_000)?;
    check!(v2.starts_with("replied 3 "), "ping-guest (fragmented): the peer says {v2:?}");
    kprintln!("OPOS-METRIC net_ping target=guest_from_peer len=56 peer=\"{v}\"");
    Ok(())
}

pub fn net_udp_echo() -> TestResult {
    let i = peer_side()?;
    leased(i)?;
    let s = UdpSocket::open().map_err(|e| format!("{e:?}"))?;
    let port = s.bind(Ipv4::UNSPECIFIED, 0).map_err(|e| format!("bind: {e:?}"))?.port;
    const N: u32 = 300;
    let sizes = [1472usize, 1473, 4000, 9000, 65_507];
    ask(&format!("serve {}", N + sizes.len() as u32));
    let mut rr = Rtt::new();
    for k in 0..N {
        let t = cpu::rdtsc();
        let msg: Vec<u8> = (0..64).map(|j| (k as usize + j) as u8).collect();
        s.send_to(PEER_IP, 7, &msg).map_err(|e| format!("send {k}: {e:?}"))?;
        let d = s.recv(5_000).map_err(|e| format!("echo {k}: {e:?}"))?;
        check!(d.data == msg && d.from == opos_net::IpAddr::V4(PEER_IP) && d.port == 7 && d.to == opos_net::IpAddr::V4(GUEST_IP) && d.iface == i, "echo {k}: {} bytes from {}:{}", d.data.len(), d.from, d.port);
        rr.add(us_of(t));
    }
    for &n in &sizes {
        let msg: Vec<u8> = (0..n).map(|j| (j * 5 + j / 300) as u8).collect();
        s.send_to(PEER_IP, 7, &msg).map_err(|e| format!("send {n} bytes: {e:?}"))?;
        let d = s.recv(10_000).map_err(|e| format!("echo of {n} bytes: {e:?}"))?;
        check!(d.data == msg, "{n} bytes came back as {}", d.data.len());
    }
    let v = verdict(60_000)?;
    check!(v.starts_with("served "), "serve: the peer says {v:?}");
    kprintln!("OPOS-METRIC net_udp_rr target=peer len=64 port={port} {}", rr.show());
    Ok(())
}

/// The datagram `frags` sends: byte `i` (the peer's rule, written again).
fn frag_byte(i: usize) -> u8 {
    (i * 7 + 3 + i / 509) as u8
}

pub fn net_fragments() -> TestResult {
    let i = peer_side()?;
    leased(i)?;
    let s = UdpSocket::open().map_err(|e| format!("{e:?}"))?;
    s.bind(Ipv4::UNSPECIFIED, 4000).map_err(|e| format!("bind: {e:?}"))?;
    let want: Vec<u8> = (0..3000).map(frag_byte).collect();
    for mode in ["forward", "reverse", "shuffle", "dup"] {
        let v = peer(&format!("frags {mode} 3000 4000"), 30_000)?;
        check!(v.starts_with("sent "), "frags {mode}: the peer says {v:?}");
        let d = s.recv(5_000).map_err(|e| format!("{mode}: {e:?}"))?;
        check!(d.data == want && d.port == 5555, "{mode}: {} bytes from port {}", d.data.len(), d.port);
        check!(s.recv(300) == Err(Error::WouldBlock), "{mode}: a second datagram arrived");
    }
    let before = net::with(|s, _, _| s.stats.dropped(Drop::ReassemblyOverlap)).unwrap_or(0);
    let v = peer("frags overlap 3000 4000", 30_000)?;
    check!(v.starts_with("sent "), "frags overlap: the peer says {v:?}");
    check!(s.recv(1_000) == Err(Error::WouldBlock), "a datagram with overlapping fragments was delivered");
    let after = net::with(|s, _, _| s.stats.dropped(Drop::ReassemblyOverlap)).unwrap_or(0);
    check!(after == before + 1, "{} overlaps counted", after - before);
    Ok(())
}

pub fn net_icmp_errors() -> TestResult {
    let i = peer_side()?;
    leased(i)?;
    // Sent: port and protocol unreachable, quoting the datagram.
    let v = peer("udp-closed 4999", 30_000)?;
    check!(v == "port unreachable", "udp-closed: the peer says {v:?}");
    let v = peer("proto-unknown", 30_000)?;
    check!(v == "protocol unreachable", "proto-unknown: the peer says {v:?}");
    // Rate-limited: a burst draws at most the bucket's ten.
    crate::sched::sleep_ms(1_100);
    let v = peer("icmp-burst 50 4998", 30_000)?;
    let k: u32 = v.strip_prefix("unreachable ").and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).ok_or_else(|| format!("icmp-burst: the peer says {v:?}"))?;
    check!((5..=12).contains(&k), "{k} errors for a burst of 50 (the limit is a bucket of 10, one more each 100 ms)");
    // Received: a datagram to a closed port of the peer.
    let s = UdpSocket::open().map_err(|e| format!("{e:?}"))?;
    ask("serve 1");
    s.send_to(PEER_IP, 9, b"closed?").map_err(|e| format!("send: {e:?}"))?;
    let r = s.recv(5_000);
    let v = verdict(30_000)?;
    check!(v == "served 1", "serve: the peer says {v:?}");
    check!(r == Err(Error::ConnectionReset { from: opos_net::IpAddr::V4(PEER_IP) }), "after port unreachable from the peer: {r:?}");
    Ok(())
}

pub fn net_arp_conflict() -> TestResult {
    let i = peer_side()?;
    net::with(|s, _, _| s.forget_dhcp_address(i));
    let seq = net::event_seq();
    ask("dhcp conflict");
    net::with(|s, d, now| s.restart_dhcp(now, d, i));
    let v = verdict(90_000)?;
    check!(v == "declined 192.0.2.16", "dhcp conflict: the peer says {v:?}");
    let e = net::wait_event(seq, 5_000, |e| matches!(e, Event::Declined { iface, addr } if *iface == i && *addr == Ipv4::new(192, 0, 2, 16)));
    check!(e.is_some(), "no Declined event");
    check!(net::address(i).is_none(), "the declined address is in use: {:?}", net::address(i));
    // A good lease again for the tests after this one.
    take_lease(i, "3600")?;
    Ok(())
}

pub fn net_dhcp_lease_times() -> TestResult {
    let i = peer_side()?;
    // Renewed at T1 (5 s).
    take_lease(i, "10 5 8")?;
    let seq = net::event_seq();
    let v = peer("dhcp renew", 60_000)?;
    check!(v == "renewed", "dhcp renew: the peer says {v:?}");
    check!(net::wait_event(seq, 5_000, |e| matches!(e, Event::Leased { iface, renewed: true, .. } if *iface == i)).is_some(), "no renewed lease");
    // Rebound at T2 (8 s) when the renewal at T1 gets no answer.
    let seq = net::event_seq();
    let v = peer("dhcp rebind", 60_000)?;
    check!(v == "rebound after 1 ignored", "dhcp rebind: the peer says {v:?}");
    let Some(Event::Leased { lease, .. }) = net::wait_event(seq, 5_000, |e| matches!(e, Event::Leased { iface, renewed: true, .. } if *iface == i)) else {
        return Err("no rebound lease".into());
    };
    // Lost at expiry (10 s) when nobody answers: by the lease's own time, as
    // the peer's verdict above comes late when the host is busy.
    let seq = net::event_seq();
    ask("dhcp silent 12000");
    let gone = net::wait_event(seq, 15_000, |e| matches!(e, Event::Unbound { iface, addr } if *iface == i && *addr == GUEST_IP));
    let late_us = time::now_us() as i64 - lease.expires_at() as i64;
    let v = verdict(30_000)?;
    check!(lease.lease_s == 10, "a lease of {} s, expected 10", lease.lease_s);
    check!(gone.is_some(), "the address outlived its lease (peer: {v:?})");
    check!((0..=1_000_000).contains(&late_us), "the address went {late_us} us after its lease ended");
    let n: u32 = v.strip_prefix("ignored ").and_then(|n| n.parse().ok()).ok_or_else(|| format!("dhcp silent: the peer says {v:?}"))?;
    check!(n >= 3, "only {n} DHCP messages while the lease ran out (a renewal, a rebinding, a DISCOVER at least)");
    check!(net::address(i).is_none(), "an address after expiry: {:?}", net::address(i));
    let id = net::identities().into_iter().find(|x| x.index == i).ok_or("no identity")?;
    check!(config::read(&id.guid, "DhcpIPAddress").as_deref() == Some("0.0.0.0"), "DhcpIPAddress after expiry: {:?}", config::read(&id.guid, "DhcpIPAddress"));
    // Lost to a NAK at the renewal.
    take_lease(i, "10 5 8")?;
    let seq = net::event_seq();
    let v = peer("dhcp nak", 60_000)?;
    check!(v == "naked renew", "dhcp nak: the peer says {v:?}");
    check!(net::wait_event(seq, 5_000, |e| matches!(e, Event::Unbound { iface, .. } if *iface == i)).is_some(), "the address stayed after a NAK");
    let state = net::with(|s, _, _| s.interface(i).and_then(|f| f.dhcp.as_ref()).map(|c| c.state)).flatten();
    check!(state == Some(opos_net::dhcp::State::Selecting), "after the NAK the client is {state:?}");
    take_lease(i, "3600")?;
    Ok(())
}

pub fn net_dhcp_init_reboot() -> TestResult {
    let i = peer_side()?;
    leased(i)?;
    let seq = net::event_seq();
    let v = peer("link down", 30_000)?;
    check!(v == "link down", "the peer says {v:?}");
    check!(net::wait_event(seq, 5_000, |e| matches!(e, Event::Unbound { iface, .. } if *iface == i)).is_some(), "the address stayed with the link down");
    let seq = net::event_seq();
    let v = peer("link up", 30_000)?;
    check!(v == "link up", "the peer says {v:?}");
    let v = peer("dhcp reboot", 60_000)?;
    check!(v == "rebooted", "dhcp reboot: the peer says {v:?}");
    check!(net::wait_event(seq, 10_000, |e| matches!(e, Event::Leased { iface, lease, .. } if *iface == i && lease.addr == GUEST_IP)).is_some(), "no lease after INIT-REBOOT");
    check!(net::address(i) == Some((GUEST_IP, 24)), "address {:?}", net::address(i));
    Ok(())
}

pub fn net_slirp() -> TestResult {
    let i = index_of(SLIRP_MAC)?;
    // slirp's DHCP server answered at boot; wait for the lease if needed.
    let deadline = cpu::rdtsc() + time::us_to_ticks(30_000_000);
    while net::address(i).is_none() && cpu::rdtsc() < deadline {
        crate::sched::sleep_ms(20);
    }
    check!(net::address(i) == Some((SLIRP_IP, 24)), "slirp's interface: {:?}", net::address(i));
    let lease = net::with(|s, _, _| s.interface(i).and_then(|f| f.lease.clone())).flatten().ok_or("no lease")?;
    check!(lease.gateway() == Some(SLIRP_HOST) && lease.dns.first() == Some(&Ipv4::new(10, 0, 2, 3)), "slirp's lease: {lease:?}");
    let ms = net::lease_time_us(i).map_or(0, |us| us / 1000);
    kprintln!("OPOS-METRIC net_dhcp target=slirp ms={ms} (link up to lease, with three ARP probes a second apart)");
    // UDP to the host's echo service.
    let port: u16 = fwcfg::value("opos.udpecho").and_then(|p| p.parse().ok()).ok_or("no opos.udpecho")?;
    let s = UdpSocket::open().map_err(|e| format!("{e:?}"))?;
    let mut rr = Rtt::new();
    for k in 0..100u32 {
        let t = cpu::rdtsc();
        let msg = format!("datagram {k} through slirp");
        s.send_to(SLIRP_HOST, port, msg.as_bytes()).map_err(|e| format!("send {k}: {e:?}"))?;
        let d = s.recv(5_000).map_err(|e| format!("echo {k} from the host: {e:?}"))?;
        check!(d.data == msg.as_bytes() && d.from == opos_net::IpAddr::V4(SLIRP_HOST) && d.port == port && d.iface == i, "echo {k}: {d:?}");
        rr.add(us_of(t));
    }
    let big: Vec<u8> = (0..8000u32).map(|j| (j * 11) as u8).collect();
    s.send_to(SLIRP_HOST, port, &big).map_err(|e| format!("send 8000 bytes: {e:?}"))?;
    let d = s.recv(5_000).map_err(|e| format!("8000 bytes from the host: {e:?}"))?;
    check!(d.data == big, "8000 bytes came back as {}", d.data.len());
    kprintln!("OPOS-METRIC net_udp_rr target=slirp len=24 {}", rr.show());
    // slirp answers echoes to its gateway address itself.
    let rtt = pings(SLIRP_HOST, 20, 56, 5_000)?;
    kprintln!("OPOS-METRIC net_ping target=slirp len=56 {}", rtt.show());
    Ok(())
}
