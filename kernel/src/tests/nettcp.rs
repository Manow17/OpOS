//! Self-tests of TCP (Phase 6 piece 3), run by the harness's network step
//! after the stack's: on loopback, against the network peer's scripted TCP
//! (192.0.2.1, which loses, reorders and resets as its scripts say), and
//! through slirp to the harness's TCP service on the host's 127.0.0.1 (the
//! port `opos.tcpsvc` names).
//!
//! * `net_tcp_loopback`: 16 MiB each way at once between two sockets, the
//!   bytes checked. OPOS-METRIC `net_tcp` (loopback).
//! * `net_tcp_connect_rate`: connections opened, accepted and closed on
//!   loopback. OPOS-METRIC `net_tcp_connect`.
//! * `net_tcp_states`: a refused connection, a closed listener, TIME_WAIT
//!   on the side that closes first.
//! * `net_tcp_peer_loss`: 200,000 bytes to the peer, which loses three
//!   segments; they are sent again and the stream arrives whole.
//! * `net_tcp_peer_reorder`: 300,000 bytes from the peer in swapped and
//!   duplicated segments.
//! * `net_tcp_peer_zero_window`: the peer closes its window; the guest
//!   probes and then sends the rest.
//! * `net_tcp_peer_rst`: RSTs outside the window (ignored), inside it
//!   (challenge ACK) and exact (reset).
//! * `net_tcp_peer_refused`: a RST answering the guest's SYN, and the
//!   guest's RST|ACK to a SYN for a closed port.
//! * `net_tcp_peer_syn_retries`: the peer ignores two SYNs; the third, 1 s
//!   and 2 s later, gets through.
//! * `net_tcp_slirp`: echo, a 64 MiB source and a 64 MiB sink through
//!   slirp to the host. OPOS-METRIC `net_tcp` (slirp).

use super::TestResult;
use super::net::{ask, verdict};
use crate::arch::cpu;
use crate::net::{self, TcpSocket};
use crate::{fwcfg, time};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_net::Ipv4;
use opos_net::stack::Error;
use opos_net::tcp::State;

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

const PEER_IP: Ipv4 = Ipv4::new(192, 0, 2, 1);
const SLIRP_HOST: Ipv4 = Ipv4::new(10, 0, 2, 2);

/// Byte `k` of the streams the tests send (the peer and the host's
/// service compute the same).
fn pattern(k: usize) -> u8 {
    (k.wrapping_mul(31) ^ (k >> 9)) as u8
}

fn fill(buf: &mut [u8], from: usize) {
    for (i, b) in buf.iter_mut().enumerate() {
        *b = pattern(from + i);
    }
}

/// The first byte of `got` (stream offset `from`) that is not the pattern.
fn mismatch(got: &[u8], from: usize) -> Option<usize> {
    got.iter().enumerate().position(|(i, &b)| b != pattern(from + i)).map(|i| from + i)
}

fn us_since(t: u64) -> u64 {
    time::ticks_to_us(cpu::rdtsc() - t).max(1)
}

/// Megabytes (10^6 bytes) a second, with two decimals.
fn mbps(bytes: usize, us: u64) -> String {
    let centi = bytes as u64 * 100 / us.max(1);
    format!("{}.{:02}", centi / 100, centi % 100)
}

fn e(what: &str) -> impl Fn(Error) -> String + '_ {
    move |err| format!("{what}: {err:?}")
}

/// Leaves the peer's link with an address; drains the peer's queue.
fn peer_ready() -> Result<(), String> {
    super::netstack::peer_ready()
}

/// A listener on 127.0.0.1 at an ephemeral port.
fn local_listener(backlog: usize) -> Result<(TcpSocket, u16), String> {
    let l = TcpSocket::open().map_err(e("open"))?;
    let at = l.bind(Ipv4::LOCALHOST, 0).map_err(e("bind"))?;
    l.listen(backlog).map_err(e("listen"))?;
    Ok((l, at.port))
}

/// A connected pair on loopback: (the connecting side, the accepted one).
fn local_pair() -> Result<(TcpSocket, TcpSocket), String> {
    let (l, port) = local_listener(4)?;
    let a = TcpSocket::open().map_err(e("open"))?;
    a.connect(Ipv4::LOCALHOST, port, 5_000).map_err(e("connect"))?;
    let (b, _) = l.accept(5_000).map_err(e("accept"))?;
    Ok((a, b))
}

pub fn net_tcp_loopback() -> TestResult {
    const LEN: usize = 16 << 20;
    let (a, b) = local_pair()?;
    let (ia, ib) = (a.id(), b.id());
    // Both directions at once, under one lock: each side sends what its
    // buffer takes and reads what has come.
    let mut sent = [0usize; 2];
    let mut got = [0usize; 2];
    let mut done_us = [0u64; 2];
    let mut chunk = alloc::vec![0u8; 16_384];
    let mut rbuf = alloc::vec![0u8; 65_536];
    let t = cpu::rdtsc();
    let r = net::wait_for(120_000, |s, d, now| {
        let mut progress = true;
        while progress {
            progress = false;
            for (k, (from, to)) in [(ia, ib), (ib, ia)].into_iter().enumerate() {
                if sent[k] < LEN {
                    let n = chunk.len().min(LEN - sent[k]);
                    fill(&mut chunk[..n], sent[k]);
                    match s.tcp_send(now, d, from, &chunk[..n]) {
                        Ok(m) => {
                            sent[k] += m;
                            progress |= m > 0;
                        }
                        Err(Error::WouldBlock) => {}
                        Err(err) => return Some(Err(format!("send {k}: {err:?}"))),
                    }
                    if sent[k] == LEN {
                        if let Err(err) = s.tcp_shutdown(now, d, from) {
                            return Some(Err(format!("shutdown {k}: {err:?}")));
                        }
                    }
                }
                loop {
                    match s.tcp_recv(now, d, to, &mut rbuf) {
                        Ok(0) => {
                            if done_us[k] == 0 {
                                done_us[k] = us_since(t);
                            }
                            break;
                        }
                        Ok(m) => {
                            if let Some(at) = mismatch(&rbuf[..m], got[k]) {
                                return Some(Err(format!("direction {k}: byte {at} differs")));
                            }
                            got[k] += m;
                            progress = true;
                        }
                        Err(Error::WouldBlock) => break,
                        Err(err) => return Some(Err(format!("recv {k}: {err:?}"))),
                    }
                }
            }
            // Let the loopback queue run (the net thread does it too).
            s.poll(now, d);
        }
        (done_us[0] != 0 && done_us[1] != 0).then_some(Ok(()))
    });
    r.ok_or_else(|| format!("stalled: sent {sent:?}, received {got:?}"))??;
    check!(got == [LEN, LEN], "received {got:?}");
    let (ra, rb) = (a.info().map_or(0, |i| i.retransmitted), b.info().map_or(0, |i| i.retransmitted));
    let mss = a.info().map_or(0, |i| i.mss);
    kprintln!(
        "OPOS-METRIC net_tcp target=loopback out_mbps={} in_mbps={} len={LEN} mss={mss} retransmitted={} (both ways at once on one CPU)",
        mbps(LEN, done_us[1]),
        mbps(LEN, done_us[0]),
        ra + rb
    );
    drop(a);
    drop(b);
    Ok(())
}

pub fn net_tcp_connect_rate() -> TestResult {
    const N: u32 = 500;
    let (l, port) = local_listener(16)?;
    let t = cpu::rdtsc();
    for k in 0..N {
        let a = TcpSocket::open().map_err(e("open"))?;
        a.connect(Ipv4::LOCALHOST, port, 5_000).map_err(|err| format!("connect {k}: {err:?}"))?;
        let (b, _) = l.accept(5_000).map_err(|err| format!("accept {k}: {err:?}"))?;
        a.send_all(b"x", 1_000).map_err(e("send"))?;
        let mut one = [0u8; 1];
        check!(b.recv(&mut one, 5_000) == Ok(1) && one[0] == b'x', "connection {k}: no byte");
        drop(a);
        drop(b);
    }
    let us = us_since(t);
    let per_s = u64::from(N) * 1_000_000 / us;
    kprintln!("OPOS-METRIC net_tcp_connect target=loopback per_s={per_s} n={N} (connect, accept, one byte, close both)");
    // The side that closed first waits in TIME_WAIT.
    let waiting = net::with(|s, _, _| s.tcp_sockets().into_iter().filter(|i| i.state == State::TimeWait).count()).unwrap_or(0);
    check!(waiting > 0, "no connection in TIME_WAIT");
    Ok(())
}

pub fn net_tcp_states() -> TestResult {
    // Nobody listens: refused at once.
    let (l, port) = local_listener(1)?;
    drop(l);
    let a = TcpSocket::open().map_err(e("open"))?;
    check!(a.connect(Ipv4::LOCALHOST, port, 5_000) == Err(Error::Refused), "connect to a closed port");
    // Closing first leaves TIME_WAIT; the other side goes through
    // CLOSE_WAIT and LAST_ACK to nothing.
    let (a, b) = local_pair()?;
    a.shutdown().map_err(e("shutdown"))?;
    check!(b.wait_state(5_000, |st| st == State::CloseWait) == Some(State::CloseWait), "no CLOSE_WAIT: {:?}", b.state());
    check!(a.wait_state(5_000, |st| st == State::FinWait2) == Some(State::FinWait2), "no FIN_WAIT_2: {:?}", a.state());
    let mut buf = [0u8; 8];
    check!(b.recv(&mut buf, 1_000) == Ok(0), "no end of stream");
    b.shutdown().map_err(e("shutdown"))?;
    check!(a.wait_state(5_000, |st| st == State::TimeWait) == Some(State::TimeWait), "no TIME_WAIT: {:?}", a.state());
    check!(b.wait_state(5_000, |st| st == State::Closed) == Some(State::Closed), "{:?}", b.state());
    // Abort resets the other side.
    let (a, b) = local_pair()?;
    a.abort();
    check!(b.wait_state(5_000, |st| st == State::Closed).is_some(), "{:?}", b.state());
    check!(b.recv(&mut buf, 100) == Err(Error::Reset), "after a reset");
    Ok(())
}

/// Sends `len` bytes of the pattern on `s`, shuts it and waits for the
/// connection to finish.
fn send_and_close(s: &TcpSocket, len: usize, timeout_ms: u64) -> Result<(), String> {
    let mut buf = alloc::vec![0u8; 65_536];
    let mut k = 0;
    while k < len {
        let n = buf.len().min(len - k);
        fill(&mut buf[..n], k);
        s.send_all(&buf[..n], timeout_ms).map_err(|err| format!("send at {k}: {err:?}"))?;
        k += n;
    }
    s.shutdown().map_err(e("shutdown"))?;
    let st = s.wait_state(timeout_ms, |st| matches!(st, State::TimeWait | State::Closed));
    check!(st == Some(State::TimeWait), "after sending {len} bytes: {st:?}, {:?}", s.info());
    Ok(())
}

pub fn net_tcp_peer_loss() -> TestResult {
    peer_ready()?;
    ask("tcp-sink 5001 200000 3,4,10");
    let s = TcpSocket::open().map_err(e("open"))?;
    s.connect(PEER_IP, 5001, 10_000).map_err(e("connect"))?;
    send_and_close(&s, 200_000, 60_000)?;
    let v = verdict(30_000)?;
    check!(v.starts_with("received 200000 bytes, 3 dropped,") && v.ends_with("closed"), "the peer says {v:?}");
    let info = s.info().ok_or("no socket")?;
    check!(info.retransmitted >= 3, "retransmitted {}", info.retransmitted);
    kprintln!("  tcp-sink: {v}; srtt {:?} us, rto {} us", info.srtt_us, info.rto_us);
    Ok(())
}

pub fn net_tcp_peer_reorder() -> TestResult {
    peer_ready()?;
    let l = TcpSocket::open().map_err(e("open"))?;
    l.bind(Ipv4::UNSPECIFIED, 5002).map_err(e("bind"))?;
    l.listen(1).map_err(e("listen"))?;
    ask("tcp-source 5002 300000");
    let (c, from) = l.accept(10_000).map_err(e("accept"))?;
    check!(from.addr == PEER_IP.into() && from.port == 40_000, "from {from}");
    let got = c.recv_to_end(400_000, 60_000).map_err(e("recv"))?;
    check!(got.len() == 300_000, "received {} bytes", got.len());
    if let Some(at) = mismatch(&got, 0) {
        return Err(format!("byte {at} differs"));
    }
    drop(c);
    let v = verdict(30_000)?;
    check!(v.starts_with("sent 300000 bytes, ") && v.ends_with("closed"), "the peer says {v:?}");
    let ooo = net::with(|s, _, _| s.stats.tcp.out_of_order).unwrap_or(0);
    check!(ooo > 0, "no segment came out of order");
    Ok(())
}

pub fn net_tcp_peer_zero_window() -> TestResult {
    peer_ready()?;
    let probes0 = net::with(|s, _, _| s.stats.tcp.persist_probes).unwrap_or(0);
    ask("tcp-zero-window 5003 20000");
    let s = TcpSocket::open().map_err(e("open"))?;
    s.connect(PEER_IP, 5003, 10_000).map_err(e("connect"))?;
    send_and_close(&s, 20_000, 30_000)?;
    let v = verdict(30_000)?;
    let probes: u32 = v.strip_prefix("probes ").and_then(|r| r.split(',').next()).and_then(|n| n.parse().ok()).unwrap_or(0);
    check!(v.ends_with("received 20000 bytes, closed") && (2..=6).contains(&probes), "the peer says {v:?}");
    let sent = net::with(|s, _, _| s.stats.tcp.persist_probes).unwrap_or(0) - probes0;
    check!(sent >= u64::from(probes), "probes counted {sent}, the peer saw {probes}");
    Ok(())
}

pub fn net_tcp_peer_rst() -> TestResult {
    peer_ready()?;
    let c0 = net::with(|s, _, _| s.stats.tcp.challenge_acks).unwrap_or(0);
    ask("tcp-rst 5004");
    let s = TcpSocket::open().map_err(e("open"))?;
    s.connect(PEER_IP, 5004, 10_000).map_err(e("connect"))?;
    let v = verdict(30_000)?;
    check!(v == "ignored, challenged, reset", "the peer says {v:?}");
    check!(s.state() == Some(State::Closed), "{:?}", s.state());
    check!(s.info().and_then(|i| i.error) == Some(Error::Reset), "{:?}", s.info());
    let c = net::with(|s, _, _| s.stats.tcp.challenge_acks).unwrap_or(0) - c0;
    check!(c == 1, "{c} challenge ACKs");
    Ok(())
}

pub fn net_tcp_peer_refused() -> TestResult {
    peer_ready()?;
    ask("tcp-refuse 5005 5006");
    let s = TcpSocket::open().map_err(e("open"))?;
    check!(s.connect(PEER_IP, 5005, 10_000) == Err(Error::Refused), "connect: {:?}", s.info());
    let v = verdict(30_000)?;
    check!(v == "refused, rst-ack", "the peer says {v:?}");
    Ok(())
}

pub fn net_tcp_peer_syn_retries() -> TestResult {
    peer_ready()?;
    ask("tcp-syn-late 5007 2");
    let s = TcpSocket::open().map_err(e("open"))?;
    s.connect(PEER_IP, 5007, 15_000).map_err(e("connect"))?;
    send_and_close(&s, 0, 10_000)?;
    let v = verdict(30_000)?;
    let at: Vec<u64> = v.strip_prefix("syns at ").and_then(|r| r.split(" ms").next()).map(|r| r.split(' ').filter_map(|n| n.parse().ok()).collect()).unwrap_or_default();
    check!(at.len() == 3 && v.ends_with("closed"), "the peer says {v:?}");
    // 1 s, then 2 s (Windows's initial RTO, doubled).
    check!((800..1400).contains(&(at[1] - at[0])) && (1700..2600).contains(&(at[2] - at[1])), "SYNs at {at:?} ms");
    Ok(())
}

pub fn net_tcp_slirp() -> TestResult {
    let port: u16 = fwcfg::value("opos.tcpsvc").and_then(|p| p.parse().ok()).ok_or("no opos.tcpsvc")?;
    // Echo.
    let s = TcpSocket::open().map_err(e("open"))?;
    s.set_nodelay(true).map_err(e("nodelay"))?;
    s.connect(SLIRP_HOST, port, 10_000).map_err(e("connect"))?;
    s.send_all(b"echo\n", 5_000).map_err(e("send"))?;
    let mut sent = Vec::new();
    for k in 0..50 {
        let line = format!("line {k} through slirp and back\n");
        s.send_all(line.as_bytes(), 5_000).map_err(e("send"))?;
        sent.extend_from_slice(line.as_bytes());
    }
    let big: Vec<u8> = (0..100_000).map(pattern).collect();
    s.send_all(&big, 10_000).map_err(e("send"))?;
    sent.extend_from_slice(&big);
    s.shutdown().map_err(e("shutdown"))?;
    let back = s.recv_to_end(sent.len() + 1, 30_000).map_err(e("echo"))?;
    check!(back == sent, "echo: {} bytes back of {}", back.len(), sent.len());
    drop(s);
    // 64 MiB from the host.
    const LEN: usize = 64 << 20;
    let s = TcpSocket::open().map_err(e("open"))?;
    s.connect(SLIRP_HOST, port, 10_000).map_err(e("connect"))?;
    s.send_all(format!("source {LEN}\n").as_bytes(), 5_000).map_err(e("send"))?;
    let t = cpu::rdtsc();
    let mut buf = alloc::vec![0u8; 65_536];
    let mut k = 0;
    loop {
        match s.recv(&mut buf, 30_000) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(at) = mismatch(&buf[..n], k) {
                    return Err(format!("source: byte {at} differs"));
                }
                k += n;
                check!(k <= LEN, "source: more than {LEN} bytes");
            }
            Err(err) => return Err(format!("source at {k}: {err:?}")),
        }
    }
    let in_us = us_since(t);
    check!(k == LEN, "source: {k} bytes of {LEN}");
    drop(s);
    // 64 MiB to the host.
    let s = TcpSocket::open().map_err(e("open"))?;
    s.connect(SLIRP_HOST, port, 10_000).map_err(e("connect"))?;
    s.send_all(format!("sink {LEN}\n").as_bytes(), 5_000).map_err(e("send"))?;
    let t = cpu::rdtsc();
    let mut k = 0;
    while k < LEN {
        let n = buf.len().min(LEN - k);
        fill(&mut buf[..n], k);
        s.send_all(&buf[..n], 30_000).map_err(|err| format!("sink at {k}: {err:?}"))?;
        k += n;
    }
    s.shutdown().map_err(e("shutdown"))?;
    let answer = s.recv_to_end(64, 60_000).map_err(e("the sink's answer"))?;
    let out_us = us_since(t);
    check!(answer == format!("ok {LEN}\n").as_bytes(), "the host says {:?}", String::from_utf8_lossy(&answer));
    let info = s.info().ok_or("no socket")?;
    kprintln!(
        "OPOS-METRIC net_tcp target=slirp out_mbps={} in_mbps={} len={LEN} mss={} srtt_us={:?} retransmitted={}",
        mbps(LEN, out_us),
        mbps(LEN, in_us),
        info.mss,
        info.srtt_us,
        info.retransmitted
    );
    Ok(())
}
